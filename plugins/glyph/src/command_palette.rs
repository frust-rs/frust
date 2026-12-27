//! Glyph command palette: the signature
//! amber-ring overlay — a prompt-prefixed search field over a filtered result
//! list, the Glyph recipe over the existing navigator transparent-push modal
//! plumbing.
//!
//! # Controlled component (the app owns the query and the filtering)
//!
//! The palette is a **controlled** component: it takes the current query string
//! plus the already-filtered `items: Vec<`[`PaletteItem`]`>` and streams input
//! changes back through [`on_query`](CommandPaletteView::on_query). There is
//! **no internal fuzzy engine** — filtering `items` down for a given query is
//! the app's job (v1). A row tap fires [`on_select`](CommandPaletteView::on_select)
//! with the row's index into the *currently supplied* `items`.
//!
//! # Navigator-modal architecture (reuse, don't fork)
//!
//! Like [`crate::dialog`], the palette is pushed as a **transparent
//! navigator page** via [`NavigatorController::push_transparent_for_result`] —
//! the navigator's modal contract routes input only to the top page and threads
//! pointer capture / focus / IME through the page pod, and
//! [`show_command_palette`] wraps the push and wires dismissal to
//! `controller.pop()`. No nav file is edited here.
//!
//! # Enter/exit staging (widget-internal — snappier than the dialog)
//!
//! The palette drives its own enter/exit animation from `PaintCtx::frame_time`
//! (see [`crate::dialog`]'s rationale): the **panel** scales `0.96 → 1.0`
//! over the spatial `fast` duration (150ms) while the **scrim** cross-fades on
//! its own progress; exit reverses over the even-faster `instant` duration
//! (100ms) — snappier by design than the dialog (the design system's rule:
//! "exits always faster than entrances"). A scrim/Escape cancel flips the widget into its exit
//! phase and fires the state-free close callback only once the exit completes
//! (from paint — sound because `NavigatorController::pop` merely enqueues an op).
//!
//! # Focus lands in the input as the palette appears
//!
//! The query field is built with [`autofocus`](frust::TextInputView::autofocus),
//! so it requests the focus session through its own focus handle on its first
//! paint, the same programmatic-focus path the crate's dialog and sheets take
//! with `AppearFocus`. The request is the field's own, not a host's, so it is
//! granted even while a field on the page under the palette holds the session
//! (the grant replaces that session): a palette pushed from code (a shortcut,
//! or a handler of the focused field below) takes typing, the arrow keys,
//! Enter and Escape with no pointer event first.
//!
//! A palette whose grant did not land (a palette driven without a root, or a
//! request a trap refused) still takes focus at its **first event pass**,
//! routing a synthetic tap into the field while it holds no live focus. That
//! fallback is guarded against the outside-tap dismiss flash: an outside
//! `Down` is itself the start of a scrim-dismiss gesture, so the fallback is
//! skipped exactly when the first event *is* that `Down` (checked by
//! [`CommandPaletteWidget::is_scrim_down`]). Dismissal tears down the page,
//! which clears the field's focus/IME per the suppressing-container contract;
//! where focus goes next is the navigator's page-pop rule, not the palette's.
//!
//! # Dismissable, and back-press parity
//!
//! [`dismissable(bool)`](CommandPaletteView::dismissable) (default `true`)
//! governs every non-explicit dismissal path together: scrim tap, Escape, and
//! a routed back press. `false` makes the palette a modal barrier — scrim tap
//! and Escape become no-ops, and [`show_command_palette`] pushes the page with
//! [`BackPolicy::Veto`] (a back press is consumed but changes nothing). `true`
//! (the default) keeps scrim/Escape dismissing as before, and the page pushes
//! with [`BackPolicy::DismissAnimated`]: a routed back press bumps a shared
//! dismiss-signal generation cell rather than popping the stack directly; the
//! widget compares it against its last-seen value once per paint (see
//! [`BackPolicy`]'s observation seam) and stages the same animated
//! [`begin_exit`](CommandPaletteWidget::begin_exit) a scrim/Escape cancel does,
//! popping itself via [`on_close`](CommandPaletteView::on_close) only once the
//! exit completes. The explicit close paths (`on_close`, a row's `on_select`)
//! always work regardless of `dismissable`.
//!
//! # Rows and groups
//!
//! A [`PaletteItem`] may carry a group, a leading glyph or icon, dim detail
//! text, emphasised match ranges of its label, a text hint, key caps and an
//! enabled flag. Ungrouped items list first, uncaptioned; each group follows
//! under its caption in first-seen order. Display order can therefore differ
//! from `items` order: every callback carries the index into `items`.
//!
//! A leading mark and a caption paint in the muted ink unless given a
//! [`BadgeVariant`] tone ([`PaletteItem::mark_tone`], [`PaletteItem::group_tone`]),
//! which paints the ink [`badge`](crate::badge::badge) uses for that variant's
//! label. A tone is colour only: it is not announced, so say what it means in
//! the text too. A label or detail too long for its row ends in an ellipsis
//! before the hint and key caps. On a row too narrow for all of them the label
//! keeps a readable width: the detail gives way first, then the hint is cut and
//! at last left out, and the key caps go only when the label does not fit
//! beside them. Without the caps, a hint that fits whole shows again.
//! [`section_dividers`](CommandPaletteView::section_dividers)
//! draws a hairline above every caption but the first.
//!
//! # Highlight and keys
//!
//! One item is highlighted: kept by the widget (the first enabled item, reset
//! whenever `items` changes) unless [`highlighted`](CommandPaletteView::highlighted)
//! makes it controlled. Unmodified ArrowUp/ArrowDown (wrapping), Home/End and
//! PageUp/PageDown move it across enabled items and scroll it into view; Enter
//! activates it through `on_select` (or
//! [`on_select_with`](CommandPaletteView::on_select_with), which also reports
//! the held modifiers and lets Enter activate under any of them); hovering a
//! row highlights it; each move is reported through
//! [`on_highlight`](CommandPaletteView::on_highlight). The keys reach the
//! palette while its field holds focus through the field's `on_key` hook,
//! which declines exactly those keys (so Home/End move the highlight, not the
//! caret) and is not consulted during an IME preedit.
//!
//! With two or more groups (leading ungrouped rows count as one) an unmodified
//! Tab jumps to the first enabled row of the next group and Shift+Tab to the
//! previous one, wrapping. Both are always consumed: when no other group has
//! an enabled row the highlight stays put and focus stays on the field. With
//! fewer than two groups the field does not take Tab at all, so it is left to
//! focus traversal.
//!
//! [`on_key`](CommandPaletteView::on_key) sees every key press first, so an
//! app can bind keys the palette does not take. Like a text field's own key
//! hook it is skipped while the query field holds a live IME preedit, and it
//! always requests a redraw after running, whatever it answered.
//!
//! # Size, scrolling and panes
//!
//! The panel is as wide as the area allows up to [`max_width`](CommandPaletteView::max_width)
//! (560 by default) unless [`width`](CommandPaletteView::width) fixes it, and
//! at most [`max_height`](CommandPaletteView::max_height) tall (by default
//! [`DEFAULT_MAX_HEIGHT_FRACTION`] of the area). Rows past that scroll in a
//! clipped viewport, by wheel or drag; the input row, footer and preview stay
//! put. A row is 34 px tall unless [`row_height`](CommandPaletteView::row_height)
//! changes it, and the panel floats 14 percent down the spare height unless
//! [`top_offset`](CommandPaletteView::top_offset) fixes its top edge. The
//! preview pane shows only while the list keeps at least
//! [`PREVIEW_MIN_LIST_WIDTH`] beside it. The `empty` view replaces the list
//! when `items` is empty.
//!
//! # Semantics
//!
//! A modal `Dialog` holding the field, then a `ListBox` of `ListBoxOption`
//! rows (selected = highlighted, a click action, the visible row as bounds;
//! a row scrolled out of view still answers a routed click but takes no
//! synthesized tap) with `Heading` captions, then the footer and preview. The
//! framework has no active-descendant facility, so focus stays on the field.
//!
//! # Typeface
//!
//! The palette's own runs read their family at layout from the live type
//! scale: the prompt glyph from `headlineSmall` (Space Mono under Glyph's own
//! scale), the row labels and details from `bodyLarge` and the hints and
//! captions from `bodySmall` (both IBM Plex Mono), so a theme swap reshapes
//! them (see [`crate::badge`]'s Typeface section); unthemed, each falls back to
//! the matching Glyph stack. The query field takes the theme's monospace family
//! ([`frust::TextInput`]'s `themed_mono_family`, IBM Plex Mono under Glyph's
//! baseline), so a theme that swaps its monospace family reshapes it; unthemed,
//! it keeps the explicit IBM Plex Mono stack.
//!
//! # Query ink
//!
//! The query field's text style is explicit (its size and weight need it), and
//! an explicit style fixes the field's text colour, while a view's build has no
//! theme to read. So the palette resolves the query ink from the theme at
//! layout (the theme's `on_surface`, the same token as the row labels; unthemed,
//! the Glyph dark `fg` fallback), and when it differs from the ink the field was
//! built with it owes a rebuild, which restyles the field. The field's caret and
//! placeholder are not fixed by the palette: [`frust::TextInput`] resolves them
//! from the theme itself.

use crate::badge::{BadgeVariant, LayoutGuard};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, LineHeight, TextContext, TextLayout, TextOverflow,
    TextSpan, TextStyle,
};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedArgCallback, EventCtx,
    EventResult, InputEvent, Key, KeyEvent, LayoutCtx, Modifiers, NamedKey, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, Role, ScrollDelta, SemanticsCtx, View, Widget, any,
};
use frust::input::{TOUCH_SLOP, WHEEL_LINE_PX};
use frust::{Curve, FrameTime, IconData, KeyEventResult};
use frust::{StatusPalette, Theme};
use kurbo::{Affine, BezPath, Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

use frust::Timing;
use frust::{BackPolicy, NavigatorController, PopResult, PushOptions};
use frust::{TextInputView, TextInputWidget, text_input};
use frust::{TransitionDriver, TransitionSpec, make_driver};

use crate::kbd::{GlyphKbdSize, KbdCaps};
use crate::press::presses;
use crate::slot::reconcile_view_slot;

/// Panel padding on all four edges, in logical px.
const PANEL_PAD: f64 = 8.0;
/// The prompt-prefixed input row height, in logical px.
const INPUT_ROW_H: f64 = 40.0;
/// The default [`row_height`](CommandPaletteView::row_height), in logical px.
const ROW_H: f64 = 34.0;
/// A group caption's height, in logical px.
const CAPTION_H: f64 = 28.0;
/// Horizontal padding inside the input row and result rows.
const ROW_PAD_X: f64 = 12.0;
/// Gap between the prompt glyph and the input field.
const PROMPT_GAP: f64 = 8.0;
/// The leading mark's box edge, in logical px.
const MARK_W: f64 = 16.0;
/// Gap between the leading mark and the label.
const MARK_GAP: f64 = 10.0;
/// Gap between the label and its detail text.
const DETAIL_GAP: f64 = 8.0;
/// Gap before the trailing hint text and before the key caps.
const TRAIL_GAP: f64 = 8.0;
/// The share of a row's text width a long label keeps beside a long detail.
const LABEL_SHARE: f64 = 0.6;
/// The narrowest a cut label paints beside the trailing hint and key caps:
/// about four [`LABEL_SIZE`] characters and the ellipsis, enough to tell most
/// rows apart.
const LABEL_MIN_W: f64 = 40.0;
/// The room kept free for a label. A cut lands between characters, so the run
/// can end up to one character short of its bound; the extra em covers that.
const LABEL_RESERVE: f64 = LABEL_MIN_W + LABEL_SIZE as f64;
/// Default maximum panel width, in logical px.
const MAX_WIDTH: f64 = 560.0;
/// The default [`max_height`](CommandPaletteView::max_height): this fraction
/// of the available height.
pub const DEFAULT_MAX_HEIGHT_FRACTION: f64 = 0.72;
/// The default [`preview_width`](CommandPaletteView::preview_width), in logical px.
pub const DEFAULT_PREVIEW_WIDTH: f64 = 380.0;
/// The narrowest result list the preview pane may leave beside it; a panel
/// too narrow for both hides the pane and gives the list its full width.
pub const PREVIEW_MIN_LIST_WIDTH: f64 = 320.0;
/// Space between the result list and the preview pane (a hairline sits in it).
const PREVIEW_GAP: f64 = 8.0;
/// The footer row's minimum height and vertical padding, in logical px.
const FOOTER_MIN_H: f64 = 32.0;
const FOOTER_PAD_Y: f64 = 6.0;
/// Hairline width of the footer, preview and section dividers.
const DIVIDER_W: f64 = 1.0;
/// Fraction of the spare height above the panel when no
/// [`top_offset`](CommandPaletteView::top_offset) is set (a palette floats near
/// the top, not centered).
const TOP_FRACTION: f64 = 0.14;
/// The semantics slot of the first caption/option node: the dialog takes slot
/// 0 and the list box slot 1.
const FIRST_LINE_SLOT: usize = 2;

/// The default [`prompt`](CommandPaletteView::prompt) (a shell-style caret
/// prefix).
const PROMPT: &str = ">";
/// Prompt/label/hint type sizes, in logical px.
const PROMPT_SIZE: f32 = 13.0;
const LABEL_SIZE: f32 = 13.0;
const HINT_SIZE: f32 = 11.0;
const LINE_HEIGHT: f32 = 1.4;

/// Unthemed-fallback panel surface (Glyph dark `bg-overlay` `#272d3d`).
const CONTAINER: Color = Color::from_rgb8(0x27, 0x2d, 0x3d);
/// Unthemed-fallback amber ring (Glyph dark accent `#ffb627`).
const RING: Color = Color::from_rgb8(0xff, 0xb6, 0x27);
/// Unthemed-fallback label ink (Glyph dark `fg` `#f2ead9`).
const LABEL_INK: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);
/// Unthemed-fallback hint/muted ink (Glyph dark `fg-muted` `#a39c88`).
const MUTED_INK: Color = Color::from_rgb8(0xa3, 0x9c, 0x88);
/// Unthemed-fallback tone inks: the badge label inks (Glyph dark).
const TONE_SUCCESS: Color = Color::from_rgb8(0x5f, 0xd8, 0x8f);
const TONE_WARNING: Color = Color::from_rgb8(0xf5, 0xc8, 0x60);
const TONE_ERROR: Color = Color::from_rgb8(0xff, 0x6b, 0x6b);
const TONE_INFO: Color = Color::from_rgb8(0x5e, 0xc8, 0xd8);
/// Unthemed-fallback highlighted-row wash (Glyph dark `bg-hover`).
const HOVER: Color = Color::from_rgb8(0x22, 0x28, 0x35);
/// Unthemed-fallback divider hairline (Glyph dark `border` `#2a2d33`).
const DIVIDER: Color = Color::from_rgb8(0x2a, 0x2d, 0x33);
/// Unthemed-fallback scrim base color.
const SCRIM: Color = Color::from_rgb8(0x00, 0x00, 0x00);
/// Unthemed-fallback corner radius (Glyph `--radius-lg` 14px).
const RADIUS: f64 = 14.0;
/// The ring's alpha over its amber accent (a soft glow, not a hard 1px line).
const RING_ALPHA: f32 = 0.7;
/// Ring width, in logical px.
const RING_WIDTH: f64 = 1.5;
/// Corner-rounding tolerance for the ring stroke.
const PATH_TOLERANCE: f64 = 0.1;
/// Scrim opacity at full enter.
const SCRIM_ALPHA: f32 = 0.55;
/// Alpha of the pressed-row wash over the label ink.
const PRESS_WASH_ALPHA: f32 = 0.08;
/// Alpha a disabled row paints at.
const DISABLED_ALPHA: f32 = 0.38;

/// Chrome-level shadow fallback.
const SHADOW_Y: f64 = 12.0;
const SHADOW_BLUR: f64 = 32.0;
const SHADOW_ALPHA: f32 = 0.45;

/// Panel enter scale start (`0.96 → 1.0`).
const ENTER_SCALE_START: f64 = 0.96;
/// Enter duration fallback (`durations.fast` = 150ms).
const ENTER_DURATION: Duration = Duration::from_millis(150);
/// Enter easing fallback (Glyph `spatial`).
const ENTER_CURVE: Curve = Curve::Cubic(0.34, 1.35, 0.64, 1.0);
/// Exit duration fallback (`durations.instant` = 100ms; snappier than the dialog).
const EXIT_DURATION: Duration = Duration::from_millis(100);
/// Exit easing fallback (Glyph `exit`).
const EXIT_CURVE: Curve = Curve::Cubic(0.4, 0.0, 1.0, 1.0);
/// `reduce_motion`'s collapsed crossfade duration.
const REDUCE_MOTION_DURATION: Duration = Duration::from_millis(100);

fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// The `(enter, exit)` [`Timing`]s for the current `reduce_motion` state.
fn resolve_timings(theme: Option<&Theme>) -> (Timing, Timing) {
    if theme.map(|t| t.motion.reduce_motion).unwrap_or(false) {
        let t = Timing::Duration(REDUCE_MOTION_DURATION, Curve::Linear);
        return (t, t);
    }
    match theme {
        Some(t) => (
            Timing::Duration(
                Duration::from_secs_f64(t.motion.durations.fast / 1000.0),
                t.motion.easing.spatial,
            ),
            Timing::Duration(
                Duration::from_secs_f64(t.motion.durations.instant / 1000.0),
                t.motion.easing.exit,
            ),
        ),
        None => (
            Timing::Duration(ENTER_DURATION, ENTER_CURVE),
            Timing::Duration(EXIT_DURATION, EXIT_CURVE),
        ),
    }
}

fn resolve_container(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().surface_container_highest,
        None => CONTAINER,
    }
}

fn resolve_ring(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().primary,
        None => RING,
    }
}

fn resolve_label(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().on_surface,
        None => LABEL_INK,
    }
}

fn resolve_muted(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().on_surface_variant,
        None => MUTED_INK,
    }
}

/// The ink `variant` paints a caption or a leading mark in: the label ink
/// [`crate::badge`] resolves for the same variant, tier for tier (a test holds
/// the two equal).
fn resolve_tone(theme: Option<&Theme>, variant: BadgeVariant) -> Color {
    let Some(theme) = theme else {
        return match variant {
            BadgeVariant::Success => TONE_SUCCESS,
            BadgeVariant::Warning => TONE_WARNING,
            BadgeVariant::Error => TONE_ERROR,
            BadgeVariant::Info => TONE_INFO,
            BadgeVariant::Neutral => MUTED_INK,
            BadgeVariant::Accent => RING,
        };
    };
    let scheme = theme.scheme();
    let status = theme
        .extension::<StatusPalette>()
        .map(|s| s.colors(theme.brightness));
    match variant {
        BadgeVariant::Success => status.map_or(scheme.on_primary_container, |c| c.success),
        BadgeVariant::Warning => status.map_or(scheme.on_primary_container, |c| c.warning),
        BadgeVariant::Info => status.map_or(scheme.on_primary_container, |c| c.info),
        BadgeVariant::Error => scheme.error,
        BadgeVariant::Neutral => scheme.on_surface_variant,
        BadgeVariant::Accent => scheme.primary,
    }
}

fn resolve_hover(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().surface_container_high,
        None => HOVER,
    }
}

fn resolve_divider(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().outline_variant,
        None => DIVIDER,
    }
}

fn resolve_scrim(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().scrim,
        None => SCRIM,
    }
}

fn resolve_radius(theme: Option<&Theme>) -> f64 {
    match theme {
        Some(t) => t.shape.large,
        None => RADIUS,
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
        None => (SHADOW_Y, SHADOW_BLUR, with_alpha(SCRIM, SHADOW_ALPHA)),
    }
}

fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// Glyph's UI face stack (IBM Plex Mono): the row labels' and hints' unthemed
/// family, and the query field's fixed one.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// Glyph's display face stack (Space Mono): the prompt glyph's unthemed
/// family.
fn display_face() -> FontFamily {
    FontFamily::stack_with_generic(["Space Mono"], GenericSlot::Monospace)
}

/// A palette text style in `family`.
fn palette_style(family: FontFamily, size: f32, weight: FontWeight, color: Color) -> TextStyle {
    TextStyle::new(size, color)
        .with_family(family)
        .with_weight(weight)
        .with_line_height(LineHeight::FontSizeRelative(LINE_HEIGHT))
}

/// One row of the palette. See the [module docs](self).
///
/// The fields are public, so a struct literal must name every one of them;
/// [`PaletteItem::new`] plus the builders is the stable way to make one.
#[derive(Clone, Debug)]
pub struct PaletteItem {
    /// The primary row label.
    pub label: String,
    /// An optional trailing hint (e.g. a keyboard shortcut), right-aligned.
    pub hint: Option<String>,
    /// The group the row is listed under; `None` (or an empty name) lists it
    /// first, without a caption.
    pub group: Option<String>,
    /// A leading glyph (a character run). [`icon`](Self::icon) wins when both
    /// are set.
    pub glyph: Option<String>,
    /// A leading vector icon, filled in the muted ink or
    /// [`mark_tone`](Self::mark_tone)'s.
    pub icon: Option<IconData>,
    /// Dim secondary text after the label.
    pub detail: Option<String>,
    /// Byte ranges of `label` drawn in the accent ink. A range is widened to
    /// the enclosing char boundaries; an empty, reversed or out-of-range one
    /// is ignored.
    pub matches: Vec<Range<usize>>,
    /// Key caps drawn at the trailing edge, one per part.
    pub hint_keys: Vec<String>,
    /// A disabled row dims, takes no press and is skipped by the highlight.
    pub enabled: bool,
    /// The tone of the leading glyph or icon; `None` is the muted ink.
    pub mark_tone: Option<BadgeVariant>,
    /// The tone of the caption of the row's [`group`](Self::group); `None` is
    /// the muted ink. The first row of a group (in `items` order) that sets one
    /// decides.
    pub group_tone: Option<BadgeVariant>,
}

/// Whether two optional icons are the same icon.
fn same_icon(a: &Option<IconData>, b: &Option<IconData>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.same(b),
        (None, None) => true,
        _ => false,
    }
}

impl PartialEq for PaletteItem {
    fn eq(&self, other: &Self) -> bool {
        same_icon(&self.icon, &other.icon)
            && self.label == other.label
            && self.hint == other.hint
            && self.group == other.group
            && self.glyph == other.glyph
            && self.detail == other.detail
            && self.matches == other.matches
            && self.hint_keys == other.hint_keys
            && self.enabled == other.enabled
            && self.mark_tone == other.mark_tone
            && self.group_tone == other.group_tone
    }
}

impl Eq for PaletteItem {}

impl PaletteItem {
    /// An enabled row with just a label.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hint: None,
            group: None,
            glyph: None,
            icon: None,
            detail: None,
            matches: Vec::new(),
            hint_keys: Vec::new(),
            enabled: true,
            mark_tone: None,
            group_tone: None,
        }
    }

    /// Attach a trailing hint (kbd shortcut) to this row.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// List the row under the caption `group`.
    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Lead the row with a glyph (replacing any icon).
    pub fn glyph(mut self, glyph: impl Into<String>) -> Self {
        self.glyph = Some(glyph.into());
        self.icon = None;
        self
    }

    /// Lead the row with a vector icon (replacing any glyph).
    pub fn icon(mut self, icon: impl Into<IconData>) -> Self {
        self.icon = Some(icon.into());
        self.glyph = None;
        self
    }

    /// Dim secondary text after the label.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Byte ranges of the label to emphasise (the query's matches).
    pub fn matches(mut self, matches: Vec<Range<usize>>) -> Self {
        self.matches = matches;
        self
    }

    /// Key caps at the trailing edge, one per part (for example `["Ctrl", "K"]`).
    pub fn hint_keys(mut self, keys: Vec<String>) -> Self {
        self.hint_keys = keys;
        self
    }

    /// Enable or disable the row (default `true`).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Paint the leading glyph or icon in a [`BadgeVariant`]'s ink (default
    /// `None`, the muted ink).
    pub fn mark_tone(mut self, tone: impl Into<Option<BadgeVariant>>) -> Self {
        self.mark_tone = tone.into();
        self
    }

    /// Paint the caption of the row's group in a [`BadgeVariant`]'s ink
    /// (default `None`, the muted ink). One row of the group is enough; when
    /// several set a tone, the first in `items` order decides.
    pub fn group_tone(mut self, tone: impl Into<Option<BadgeVariant>>) -> Self {
        self.group_tone = tone.into();
        self
    }
}

/// A view-held query-change callback.
type OnQuery<State> = Rc<dyn Fn(&mut State, String)>;
/// A view-held row callback (carrying an index into `items`).
type OnIndex<State> = Rc<dyn Fn(&mut State, usize)>;
/// A view-held key hook (see [`CommandPaletteView::on_key`]).
type OnKey<State> = Rc<dyn Fn(&mut State, &KeyEvent) -> KeyEventResult>;
/// A view-held modifier-aware row callback (see
/// [`CommandPaletteView::on_select_with`]).
type OnSelectWith<State> = Rc<dyn Fn(&mut State, (usize, Modifiers))>;
/// The widget-held, `State`-erased form of [`OnKey`].
type ErasedKeyHook = Box<dyn FnMut(&mut EventCtx, &KeyEvent) -> KeyEventResult>;
/// A state-free "close this palette" callback (see [`crate::dialog`]).
type OnClose = Rc<dyn Fn()>;

/// A declarative Glyph command palette. See the [module docs](self).
pub struct CommandPaletteView<State: 'static> {
    query: String,
    placeholder: String,
    items: Vec<PaletteItem>,
    on_query: OnQuery<State>,
    on_select: OnIndex<State>,
    on_key: Option<OnKey<State>>,
    on_select_with: Option<OnSelectWith<State>>,
    dismissable: bool,
    on_close: Option<OnClose>,
    /// The shared back-press dismiss-signal cell (see the [module docs](self)'s
    /// Dismissable section). Wired by [`show_command_palette`]; `None` when the
    /// palette is built/tested standalone, outside a navigator push.
    dismiss_signal: Option<Rc<Cell<u64>>>,
    highlighted: Option<usize>,
    on_highlight: Option<OnIndex<State>>,
    max_height: Option<f64>,
    width: Option<f64>,
    max_width: f64,
    preview_width: f64,
    row_height: f64,
    top_offset: Option<f64>,
    section_dividers: bool,
    prompt: String,
    prompt_icon: Option<IconData>,
    footer: Option<AnyView<State>>,
    empty: Option<AnyView<State>>,
    preview: Option<AnyView<State>>,
}

/// Create a command palette over `items`, streaming query changes to `on_query`
/// and row selections (by index into `items`) to `on_select`. Chain
/// [`query`](CommandPaletteView::query)/[`placeholder`](CommandPaletteView::placeholder)/
/// [`on_close`](CommandPaletteView::on_close); [`show_command_palette`] wires the
/// close for you.
pub fn command_palette<State, Q, S>(
    items: Vec<PaletteItem>,
    on_query: Q,
    on_select: S,
) -> CommandPaletteView<State>
where
    State: 'static,
    Q: Fn(&mut State, String) + 'static,
    S: Fn(&mut State, usize) + 'static,
{
    CommandPaletteView {
        query: String::new(),
        placeholder: "Search…".to_string(),
        items,
        on_query: Rc::new(on_query),
        on_select: Rc::new(on_select),
        on_key: None,
        on_select_with: None,
        dismissable: true,
        on_close: None,
        dismiss_signal: None,
        highlighted: None,
        on_highlight: None,
        max_height: None,
        width: None,
        max_width: MAX_WIDTH,
        preview_width: DEFAULT_PREVIEW_WIDTH,
        row_height: ROW_H,
        top_offset: None,
        section_dividers: false,
        prompt: PROMPT.to_string(),
        prompt_icon: None,
        footer: None,
        empty: None,
        preview: None,
    }
}

/// `v` when it is finite, else `fallback`; never negative.
fn sane(v: f64, fallback: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { fallback }
}

impl<State: 'static> CommandPaletteView<State> {
    /// Set the current query text (controlled — the app owns this value).
    pub fn query(mut self, query: impl Into<String>) -> Self {
        self.query = query.into();
        self
    }

    /// Set the input placeholder shown while the query is empty.
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Whether the palette can be dismissed by a scrim tap, Escape, or a
    /// routed back press (default `true`) — see the [module docs](self)'s
    /// Dismissable section. `false` turns the palette into a modal barrier for
    /// all three; the explicit close paths (`on_close`, a row's `on_select`)
    /// keep working either way. [`show_command_palette`] reads this to choose
    /// the pushed page's [`BackPolicy`].
    pub fn dismissable(mut self, dismissable: bool) -> Self {
        self.dismissable = dismissable;
        self
    }

    /// Set the state-free close callback (see [`crate::dialog`]). Fired
    /// once from paint when the exit animation completes after a scrim/Escape/
    /// back-dismiss cancel; [`show_command_palette`] wires it to
    /// `controller.pop()`.
    pub fn on_close<F: Fn() + 'static>(mut self, on_close: F) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }

    /// Wire the shared back-press dismiss-signal cell (see the
    /// [module docs](self)'s Dismissable section and [`BackPolicy`]'s
    /// observation seam). Internal wiring [`show_command_palette`] performs —
    /// not meant to be called directly by app code.
    pub fn dismiss_signal(mut self, signal: Rc<Cell<u64>>) -> Self {
        self.dismiss_signal = Some(signal);
        self
    }

    /// Control the highlighted row (an index into `items`): the palette shows
    /// this index and reports moves through [`on_highlight`](Self::on_highlight)
    /// without moving it itself. Without this call the highlight is internal.
    pub fn highlighted(mut self, index: usize) -> Self {
        self.highlighted = Some(index);
        self
    }

    /// Fire `on_highlight(state, index)` when a key or a hover moves the
    /// highlight. A reset after `items` changes is not reported.
    pub fn on_highlight(mut self, on_highlight: impl Fn(&mut State, usize) + 'static) -> Self {
        self.on_highlight = Some(Rc::new(on_highlight));
        self
    }

    /// The tallest the panel grows, in logical px; longer lists scroll.
    /// Default [`DEFAULT_MAX_HEIGHT_FRACTION`] of the available height.
    pub fn max_height(mut self, max_height: f64) -> Self {
        self.max_height = max_height.is_finite().then(|| max_height.max(0.0));
        self
    }

    /// Fix the panel width, in logical px (never wider than the area). Takes
    /// precedence over [`max_width`](Self::max_width).
    pub fn width(mut self, width: f64) -> Self {
        self.width = width.is_finite().then(|| width.max(0.0));
        self
    }

    /// The widest the panel grows when no [`width`](Self::width) is set.
    /// Default 560.
    pub fn max_width(mut self, max_width: f64) -> Self {
        self.max_width = sane(max_width, MAX_WIDTH);
        self
    }

    /// The preview pane's width (default [`DEFAULT_PREVIEW_WIDTH`]).
    pub fn preview_width(mut self, preview_width: f64) -> Self {
        self.preview_width = sane(preview_width, DEFAULT_PREVIEW_WIDTH);
        self
    }

    /// Every result row's height, in logical px (default 34). A value too small
    /// for the rows' text is raised to fit it; a non-finite one is the default.
    pub fn row_height(mut self, row_height: f64) -> Self {
        self.row_height = sane(row_height, ROW_H);
        self
    }

    /// Put the panel's top edge this many logical px below the top of the
    /// available area, moved up as far as needed to keep the whole panel
    /// inside it. `None` (the default, and what a non-finite value means)
    /// floats the panel 14 percent down the spare height.
    pub fn top_offset(mut self, top_offset: impl Into<Option<f64>>) -> Self {
        self.top_offset = top_offset.into().filter(|v| v.is_finite());
        self
    }

    /// Draw a hairline above every group caption except the first (default
    /// `false`). It takes no room of its own.
    pub fn section_dividers(mut self, section_dividers: bool) -> Self {
        self.section_dividers = section_dividers;
        self
    }

    /// The text before the query field (default `">"`), replacing any
    /// [`prompt_icon`](Self::prompt_icon). It is drawn on one line at its full
    /// width, so keep it short; an empty one leaves no gap before the field.
    pub fn prompt(mut self, prompt: impl Into<String>) -> Self {
        self.prompt = prompt.into();
        self.prompt_icon = None;
        self
    }

    /// Lead the query field with a vector icon in the prompt's accent ink
    /// instead of the [`prompt`](Self::prompt) text.
    pub fn prompt_icon(mut self, icon: impl Into<IconData>) -> Self {
        self.prompt_icon = Some(icon.into());
        self
    }

    /// A fixed row under the list (hint text, key caps).
    pub fn footer(mut self, view: impl View<State>) -> Self {
        self.footer = Some(AnyView::new(view));
        self
    }

    /// Shown instead of the list when `items` is empty.
    pub fn empty(mut self, view: impl View<State>) -> Self {
        self.empty = Some(AnyView::new(view));
        self
    }

    /// Watch every key press before the palette does, to bind keys the
    /// palette does not handle itself. The hook runs ahead of everything,
    /// Escape included. [`Handled`](KeyEventResult::Handled) consumes the key;
    /// [`Ignored`](KeyEventResult::Ignored) and
    /// [`SkipRemainingHandlers`](KeyEventResult::SkipRemainingHandlers) both
    /// let the palette handle it as usual. The hook is not consulted while the
    /// query field holds a live IME preedit (the input method owns those keys),
    /// and a redraw is requested after every run, whatever it answered, since
    /// it may have changed `State`. With two or more groups the hook also sees
    /// Tab and Shift+Tab first; the palette then consumes them (see the
    /// module's Highlight and keys section).
    pub fn on_key(mut self, f: impl Fn(&mut State, &KeyEvent) -> KeyEventResult + 'static) -> Self {
        self.on_key = Some(Rc::new(f));
        self
    }

    /// Like the constructor's `on_select`, but told which modifiers were held
    /// at the activation (Enter, a row tap or a screen-reader click). When
    /// set it replaces `on_select`, which is then never called, and Enter
    /// activates the highlighted row under any modifier combination (the
    /// query field takes none of them), so an app can tell Alt+Enter from a
    /// plain Enter.
    pub fn on_select_with(mut self, f: impl Fn(&mut State, usize, Modifiers) + 'static) -> Self {
        self.on_select_with = Some(Rc::new(move |s: &mut State, (i, m)| f(s, i, m)));
        self
    }

    /// A pane beside the results, typically rebuilt from the highlighted
    /// index. Hidden while the panel is too narrow for it (see the
    /// [module docs](self)).
    pub fn preview(mut self, view: impl View<State>) -> Self {
        self.preview = Some(AnyView::new(view));
        self
    }
}

/// Erase a view-held key hook, recovering the app state from the event
/// context (the same adapter shape as `erase_callback_arg`).
fn erase_key_hook<State: 'static>(hook: &OnKey<State>) -> ErasedKeyHook {
    let hook = hook.clone();
    Box::new(move |ctx: &mut EventCtx, key: &KeyEvent| hook(ctx.state_mut::<State>(), key))
}

/// Whether `key` is one the palette moves or activates its highlight with.
fn is_nav_key(key: &KeyEvent) -> bool {
    key.modifiers == Modifiers::default()
        && matches!(
            key.key,
            Key::Named(
                NamedKey::ArrowUp
                    | NamedKey::ArrowDown
                    | NamedKey::Home
                    | NamedKey::End
                    | NamedKey::PageUp
                    | NamedKey::PageDown
                    | NamedKey::Enter
            )
        )
}

/// The direction of a group-jump key: `Some(1)` for an unmodified Tab,
/// `Some(-1)` for Shift+Tab, else `None`.
fn is_group_key(key: &KeyEvent) -> Option<isize> {
    if key.key != Key::Named(NamedKey::Tab) {
        return None;
    }
    if key.modifiers == Modifiers::default() {
        Some(1)
    } else if key.modifiers == Modifiers::SHIFT {
        Some(-1)
    } else {
        None
    }
}

/// How many groups `items` list under: the leading ungrouped rows count as
/// one, each distinct non-empty group name as another (as [`plan_lines`]).
fn group_count(items: &[PaletteItem]) -> usize {
    let mut names: Vec<&str> = Vec::new();
    let mut ungrouped = false;
    for item in items {
        match item.group.as_deref().filter(|g| !g.is_empty()) {
            None => ungrouped = true,
            Some(g) if !names.contains(&g) => names.push(g),
            Some(_) => {}
        }
    }
    names.len() + usize::from(ungrouped)
}

/// Build the palette's [`TextInput`](frust::TextInput) child view — the query
/// value plus an `on_change` adapter that streams into `on_query`, and an
/// `on_key` hook declining the navigation keys so the palette handles them.
/// `ink` is the query text colour (see the [module docs](self)'s Query ink
/// section); the field autofocuses on its first paint (Focus section).
/// `any_enter` also declines Enter under any modifier (the view set
/// `on_select_with`), so a modified Enter never reaches the field. `group_keys`
/// also declines unmodified Tab and Shift+Tab (two or more groups); without it
/// the field leaves Tab alone. The view is returned typed, so
/// the pod holds the field's own widget and the palette can ask it
/// `is_composing` directly.
fn input_view<State: 'static>(
    query: &str,
    placeholder: &str,
    on_query: OnQuery<State>,
    ink: Color,
    any_enter: bool,
    group_keys: bool,
) -> TextInputView<State> {
    let oq = on_query;
    text_input(query.to_string(), move |s: &mut State, t: String| oq(s, t))
        .placeholder(placeholder.to_string())
        .on_key(move |_: &mut State, key: &KeyEvent| {
            if is_nav_key(key)
                || (group_keys && is_group_key(key).is_some())
                || (any_enter && key.key == Key::Named(NamedKey::Enter))
            {
                KeyEventResult::SkipRemainingHandlers
            } else {
                KeyEventResult::Ignored
            }
        })
        .autofocus(true)
        // The theme's monospace family wins at layout; the explicit stack
        // is the unthemed fallback (and the family with no theme active).
        .themed_mono_family()
        .text_style(palette_style(
            ui_face(),
            LABEL_SIZE,
            FontWeight::REGULAR,
            ink,
        ))
}

/// Push `build`'s palette as a transparent navigator page and register
/// `on_result` for the value it pops with. The scrim/Escape/back cancel is
/// wired to `controller.pop()` (an empty [`PopResult`]); the pushed page's
/// [`BackPolicy`] follows the built palette's
/// [`dismissable`](CommandPaletteView::dismissable) flag — see the
/// [module docs](self)'s Dismissable section.
pub fn show_command_palette<State, B, R>(
    controller: &NavigatorController<State>,
    build: B,
    on_result: R,
) where
    State: 'static,
    B: Fn() -> CommandPaletteView<State> + 'static,
    R: Fn(&mut State, PopResult) + 'static,
{
    let close_ctrl = controller.clone();
    // Peek the configured `dismissable` flag once, up front, to pick the
    // pushed page's back-press policy — a pure read of the (side-effect-free)
    // builder, mirroring `NavigatorController::push_with_options`'s contract
    // that a page's back policy is fixed at push time.
    let dismissable = build().dismissable;
    let back_policy = if dismissable {
        BackPolicy::DismissAnimated
    } else {
        BackPolicy::Veto
    };
    let dismiss_signal = Rc::new(Cell::new(0u64));
    let signal_for_options = dismiss_signal.clone();
    controller.push_with_options(
        move || {
            let ctrl = close_ctrl.clone();
            any::<State, _>(
                build()
                    .on_close(move || ctrl.pop())
                    .dismiss_signal(dismiss_signal.clone()),
            )
        },
        PushOptions::transparent()
            .transition(TransitionSpec::NONE)
            .back(back_policy)
            .dismiss_signal(signal_for_options)
            .on_result(on_result),
    );
}

/// A bounded run's layout, aligned to its own width so a right-to-left run
/// does not start past the room the cut left over.
fn hug(laid: TextLayout) -> TextLayout {
    laid.aligned_to(laid.size().width as f32)
}

/// The size a run takes in its row: nothing when even a bare ellipsis is wider
/// than the run's bound, in which case [`paint_run`] draws nothing.
fn run_size(layout: &TextLayout) -> Size {
    if layout.overflows_width() {
        Size::ZERO
    } else {
        layout.size()
    }
}

fn paint_run(layout: Option<&TextLayout>, origin: Point, scene: &mut dyn PaintScene) {
    if let Some(layout) = layout.filter(|l| !l.overflows_width()) {
        for run in layout.to_scene_runs(origin) {
            scene.draw_glyph_run(run);
        }
    }
}

/// The room a row keeps for a label `label` wide: all of a short one, else
/// [`LABEL_RESERVE`].
fn label_reserve(label: f64) -> f64 {
    label.min(LABEL_RESERVE)
}

/// What a row `room` wide shows at its trailing edge, given the natural widths
/// of its label, hint and key caps: the hint's width bound (`None` leaves it
/// whole) and whether the key caps show.
///
/// The hint gives up width before the key caps do, since the caps are the
/// row's shortcut; caps that leave less than [`label_reserve`] go as well, and
/// the hint then stays only if it fits whole in the room without them.
fn fit_trailing(room: f64, label: f64, hint: f64, keys: f64) -> (Option<f32>, bool) {
    let gap = |w: f64| if w > 0.0 { TRAIL_GAP + w } else { 0.0 };
    let spare = room - label_reserve(label);
    if gap(keys) > spare {
        let whole = gap(hint) <= spare;
        return (if whole { None } else { Some(0.0) }, keys <= 0.0);
    }
    let cut = gap(hint) > spare - gap(keys);
    let hint_max = (spare - gap(keys) - TRAIL_GAP).max(0.0);
    (cut.then_some(hint_max as f32), true)
}

/// The width bounds of a row's label and detail, given the `room` they share
/// and their natural widths; `None` leaves a run unbounded.
///
/// The label keeps its natural width up to [`LABEL_SHARE`] of the room and the
/// detail gets the rest; whatever one leaves unused of its share goes to the
/// other. The detail yields when that share is under [`label_reserve`].
fn share_width(room: f64, label: f64, detail: f64) -> (Option<f32>, Option<f32>) {
    let mut label_max = (room * LABEL_SHARE).max(room - detail).max(0.0);
    let mut detail_max = (room * (1.0 - LABEL_SHARE)).max(room - label).max(0.0);
    let reserve = label_reserve(label);
    if label_max < reserve {
        label_max = reserve.min(room).max(0.0);
        detail_max = (room - label_max).max(0.0);
    }
    (
        (label > label_max).then_some(label_max as f32),
        (detail > detail_max).then_some(detail_max as f32),
    )
}

/// A minimal retained text run (mirrors `crate::alert`'s `GlyphLabel`).
struct GlyphLabel {
    content: String,
    layout: Option<TextLayout>,
    /// The width of the last unbounded layout.
    natural_w: f64,
    guard: LayoutGuard,
}

impl GlyphLabel {
    fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            layout: None,
            natural_w: 0.0,
            guard: LayoutGuard::default(),
        }
    }

    /// The run's width in `style` when nothing bounds it. A run last laid out
    /// bounded in the same style answers without being laid out again.
    fn natural_width(&mut self, ctx: &mut LayoutCtx, style: &TextStyle) -> f64 {
        let current = self
            .layout
            .as_ref()
            .is_some_and(|l| self.guard.matches(style, l.max_width()));
        if !current {
            self.layout(ctx, style, None);
        }
        self.natural_w
    }

    /// Shape the run; with `max_width` it keeps to one line and ends in an
    /// ellipsis when it overflows.
    fn layout(&mut self, ctx: &mut LayoutCtx, style: &TextStyle, max_width: Option<f32>) -> Size {
        if let Some(cached) = &self.layout
            && self.guard.matches(style, max_width)
        {
            return run_size(cached);
        }
        let stamp = LayoutGuard::stamp(style);
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = if max_width.is_some() {
            hug(text_ctx.layout_bounded(
                &self.content,
                style,
                max_width,
                Some(1),
                TextOverflow::Ellipsis,
            ))
        } else {
            let laid = text_ctx.layout(&self.content, style, None);
            self.natural_w = laid.size().width;
            laid
        };
        let size = run_size(&laid);
        self.layout = Some(laid);
        self.guard.record(style, max_width, stamp);
        size
    }

    /// Unbounded [`layout`](Self::layout) in `style`, recoloured to `tone`'s ink when set.
    fn layout_toned(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        tone: Option<BadgeVariant>,
    ) -> Size {
        let Some(tone) = tone else {
            return self.layout(ctx, style, None);
        };
        let mut toned = style.clone();
        toned.color = resolve_tone(Theme::from_layout_ctx(ctx), tone);
        self.layout(ctx, &toned, None)
    }

    fn paint(&self, origin: Point, scene: &mut dyn PaintScene) {
        paint_run(self.layout.as_ref(), origin, scene);
    }
}

/// `ranges` made safe for `text`: empty, reversed and out-of-range ranges are
/// dropped, the rest widened to char boundaries, sorted and merged.
fn sanitize_ranges(text: &str, ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    let len = text.len();
    let mut out: Vec<Range<usize>> = ranges
        .iter()
        .filter(|r| r.start < r.end && r.start < len)
        .map(|r| {
            let mut start = r.start;
            while !text.is_char_boundary(start) {
                start -= 1;
            }
            let mut end = r.end.min(len);
            while !text.is_char_boundary(end) {
                end += 1;
            }
            start..end
        })
        .collect();
    out.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(out.len());
    for r in out {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// A row label whose match ranges are shaped in the emphasis ink.
struct RichLabel {
    content: String,
    emphasis: Vec<Range<usize>>,
    layout: Option<TextLayout>,
    /// The width of the last unbounded layout.
    natural_w: f64,
    guard: LayoutGuard,
    emphasis_ink: Option<Color>,
}

impl RichLabel {
    fn new(content: &str, matches: &[Range<usize>]) -> Self {
        Self {
            emphasis: sanitize_ranges(content, matches),
            content: content.to_string(),
            layout: None,
            natural_w: 0.0,
            guard: LayoutGuard::default(),
            emphasis_ink: None,
        }
    }

    /// See [`GlyphLabel::natural_width`].
    fn natural_width(&mut self, ctx: &mut LayoutCtx, style: &TextStyle, emphasis: Color) -> f64 {
        let current = self
            .layout
            .as_ref()
            .is_some_and(|l| self.guard.matches(style, l.max_width()));
        if !current {
            self.layout(ctx, style, emphasis, None);
        }
        self.natural_w
    }

    /// Shape the label in `style`, its match ranges in `emphasis`'s colour,
    /// bounded as [`GlyphLabel::layout`] is.
    fn layout(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        emphasis: Color,
        max_width: Option<f32>,
    ) -> Size {
        let ink = (!self.emphasis.is_empty()).then_some(emphasis);
        if let Some(cached) = &self.layout
            && self.guard.matches(style, max_width)
            && self.emphasis_ink == ink
        {
            return run_size(cached);
        }
        let stamp = LayoutGuard::stamp(style);
        let mut emph_style = style.clone();
        emph_style.color = emphasis;
        let mut spans = Vec::with_capacity(self.emphasis.len() * 2 + 1);
        let mut at = 0;
        for r in &self.emphasis {
            if r.start > at {
                spans.push(TextSpan::new(&self.content[at..r.start], style));
            }
            spans.push(TextSpan::new(&self.content[r.clone()], &emph_style));
            at = r.end;
        }
        if at < self.content.len() || spans.is_empty() {
            spans.push(TextSpan::new(&self.content[at..], style));
        }
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = if max_width.is_some() {
            hug(text_ctx.layout_rich_bounded(&spans, max_width, Some(1), TextOverflow::Ellipsis))
        } else {
            let laid = text_ctx.layout_rich(&spans, None);
            self.natural_w = laid.size().width;
            laid
        };
        let size = run_size(&laid);
        self.layout = Some(laid);
        self.guard.record(style, max_width, stamp);
        self.emphasis_ink = ink;
        size
    }

    fn paint(&self, origin: Point, scene: &mut dyn PaintScene) {
        paint_run(self.layout.as_ref(), origin, scene);
    }
}

/// A row's leading mark.
enum Mark {
    None,
    Glyph {
        run: Box<GlyphLabel>,
        size: Size,
    },
    /// The icon's path, already scaled into a [`MARK_W`] box.
    Icon(BezPath),
}

/// A shaped result row: its data plus lazily-shaped runs.
struct Row {
    label: RichLabel,
    label_size: Size,
    detail: Option<GlyphLabel>,
    detail_size: Size,
    hint: Option<GlyphLabel>,
    hint_size: Size,
    keys: Option<KbdCaps>,
    /// Zero when the caps are left out of a narrow row.
    keys_size: Size,
    mark: Mark,
    mark_tone: Option<BadgeVariant>,
    enabled: bool,
}

impl Row {
    /// The tallest of the row's shaped runs.
    fn text_height(&self) -> f64 {
        let mark = match &self.mark {
            Mark::Glyph { size, .. } => size.height,
            Mark::Icon(_) => MARK_W,
            Mark::None => 0.0,
        };
        [
            self.label_size,
            self.detail_size,
            self.hint_size,
            self.keys_size,
        ]
        .iter()
        .fold(mark, |h, s| h.max(s.height))
    }
}

/// One line of the result list, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineKind {
    /// A group caption (an index into the captions).
    Caption(usize),
    /// A result row (an index into `items`).
    Item(usize),
}

/// Ungrouped items first, then each group under its caption in first-seen
/// order. Returns the lines and the caption names.
fn plan_lines(items: &[PaletteItem]) -> (Vec<LineKind>, Vec<String>) {
    let mut lines = Vec::with_capacity(items.len());
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match item.group.as_deref().filter(|g| !g.is_empty()) {
            None => lines.push(LineKind::Item(i)),
            Some(g) => match groups.iter_mut().find(|(name, _)| name == g) {
                Some((_, members)) => members.push(i),
                None => groups.push((g.to_string(), vec![i])),
            },
        }
    }
    let mut names = Vec::with_capacity(groups.len());
    for (c, (name, members)) in groups.into_iter().enumerate() {
        lines.push(LineKind::Caption(c));
        lines.extend(members.into_iter().map(LineKind::Item));
        names.push(name);
    }
    (lines, names)
}

/// The palette's enter/exit lifecycle phase (see [`crate::dialog`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Enter,
    Shown,
    Exit,
    Dismissed,
}

/// The retained widget for a [`CommandPaletteView`]. See the [module docs](self).
pub struct CommandPaletteWidget {
    input: ChildPod,
    /// The query ink the input child was last built or rebuilt with.
    input_ink: Color,
    /// The query ink the last layout resolved from the theme; a rebuild
    /// restyles the input with it when it differs from `input_ink`.
    query_ink: Color,
    footer: Option<ChildPod>,
    empty: Option<ChildPod>,
    preview: Option<ChildPod>,
    prompt: GlyphLabel,
    /// Drawn instead of `prompt` when set, scaled into a [`MARK_W`] box.
    prompt_icon: Option<BezPath>,
    prompt_size: Size,
    items: Vec<PaletteItem>,
    rows: Vec<Row>,
    captions: Vec<GlyphLabel>,
    caption_sizes: Vec<Size>,
    /// Each caption's tone, parallel to `captions`.
    caption_tones: Vec<Option<BadgeVariant>>,
    /// The result list in display order.
    lines: Vec<LineKind>,
    /// Item indices in display order (the highlight walks these).
    display: Vec<usize>,
    /// Whether any row has a leading mark (every label then leaves room).
    has_marks: bool,
    on_select: ErasedArgCallback<usize>,
    on_select_with: Option<ErasedArgCallback<(usize, Modifiers)>>,
    on_key: Option<ErasedKeyHook>,
    on_highlight: Option<ErasedArgCallback<usize>>,
    /// The caller's highlighted index, when the highlight is controlled.
    controlled: Option<usize>,
    /// The widget's own highlight, when it is not.
    internal: Option<usize>,
    /// The last index reported through `on_highlight`, and whether the move
    /// asked to be scrolled into view (a hover does not).
    reported: Option<(usize, bool)>,
    max_height: Option<f64>,
    width: Option<f64>,
    max_width: f64,
    preview_width: f64,
    /// The requested row height; `row_h` is what the last layout used, at
    /// least the rows' text height.
    row_height: f64,
    row_h: f64,
    top_offset: Option<f64>,
    section_dividers: bool,
    dismissable: bool,
    on_close: Option<OnClose>,
    /// The shared back-press dismiss-signal cell (see the [module docs](self)'s
    /// Dismissable section); `None` outside a navigator push.
    dismiss_signal: Option<Rc<Cell<u64>>>,
    /// The last dismiss-signal generation this widget has observed and acted
    /// on (see [`Widget::paint`]'s observation check).
    last_seen_dismiss: u64,
    /// Panel + input-row rects in the widget's own local coordinate space.
    panel: Rect,
    input_rect: Rect,
    /// Each result row's rect (local space, at scroll offset zero), parallel
    /// to `rows`/`items`.
    row_rects: Vec<Rect>,
    /// Each caption's rect (local space, at scroll offset zero).
    caption_rects: Vec<Rect>,
    /// The clipped result-list area (local space).
    viewport: Rect,
    /// The footer row (local space); empty without a footer.
    footer_rect: Rect,
    /// Whether the preview pane fits beside the list this layout.
    preview_shown: bool,
    /// The preview pane's area (local space) while shown.
    preview_rect: Rect,
    /// How far the rows exceed the viewport; `0` when they fit.
    overflow: f64,
    /// Retained scroll offset, clamped to `[0, overflow]`.
    scroll_y: f64,
    /// Set when the highlight should be scrolled into view at the next layout.
    reveal_pending: bool,
    phase: Phase,
    driver: Option<TransitionDriver>,
    /// Whether the first event pass has run (the focus fallback, once).
    autofocused: bool,
    /// The result row a press is in flight on (fires on up-inside).
    pressed_row: Option<usize>,
    /// A press in the result list is in flight (a row press and/or a pan).
    list_down: bool,
    /// The list press crossed the touch slop and became a pan.
    panning: bool,
    down_start: Point,
    last_pan: Point,
    /// The enabled row under a hovering pointer.
    hover_row: Option<usize>,
    /// A scrim (outside-panel) press is in flight.
    scrim_captured: bool,
}

/// `icon`'s path scaled into a [`MARK_W`] box.
fn icon_path(icon: &IconData) -> BezPath {
    let (path, design) = icon.resolve();
    let scale = if design > 0.0 { MARK_W / design } else { 1.0 };
    Affine::scale(scale) * path
}

/// The tone of group `name`'s caption: the first one its rows set.
fn caption_tone(items: &[PaletteItem], name: &str) -> Option<BadgeVariant> {
    items
        .iter()
        .filter(|it| it.group.as_deref() == Some(name))
        .find_map(|it| it.group_tone)
}

fn make_rows(items: &[PaletteItem]) -> Vec<Row> {
    items
        .iter()
        .map(|it| Row {
            label: RichLabel::new(&it.label, &it.matches),
            label_size: Size::ZERO,
            detail: it.detail.as_ref().map(GlyphLabel::new),
            detail_size: Size::ZERO,
            hint: it.hint.as_ref().map(GlyphLabel::new),
            hint_size: Size::ZERO,
            keys: (!it.hint_keys.is_empty())
                .then(|| KbdCaps::new(it.hint_keys.clone(), GlyphKbdSize::Small, true)),
            keys_size: Size::ZERO,
            mark: match (&it.icon, &it.glyph) {
                (Some(icon), _) => Mark::Icon(icon_path(icon)),
                (None, Some(glyph)) => Mark::Glyph {
                    run: Box::new(GlyphLabel::new(glyph.clone())),
                    size: Size::ZERO,
                },
                (None, None) => Mark::None,
            },
            mark_tone: it.mark_tone,
            enabled: it.enabled,
        })
        .collect()
}

impl CommandPaletteWidget {
    /// Rebuild everything derived from `items`.
    fn set_items(&mut self, items: &[PaletteItem]) {
        self.items = items.to_vec();
        self.rows = make_rows(items);
        let (lines, captions) = plan_lines(items);
        self.display = lines
            .iter()
            .filter_map(|l| match l {
                LineKind::Item(i) => Some(*i),
                LineKind::Caption(_) => None,
            })
            .collect();
        self.lines = lines;
        self.caption_tones = captions.iter().map(|c| caption_tone(items, c)).collect();
        self.caption_sizes = vec![Size::ZERO; captions.len()];
        self.captions = captions.into_iter().map(GlyphLabel::new).collect();
        self.has_marks = items
            .iter()
            .any(|it| it.glyph.is_some() || it.icon.is_some());
        self.internal = self.first_enabled();
    }
}

impl<State: 'static> View<State> for CommandPaletteView<State> {
    type Element = CommandPaletteWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> CommandPaletteWidget {
        // No theme reaches a build: the field starts on the unthemed ink and
        // the first layout under a theme restyles it (module docs' Query ink).
        let input = frust::authoring::build_child(
            &input_view::<State>(
                &self.query,
                &self.placeholder,
                self.on_query.clone(),
                LABEL_INK,
                self.on_select_with.is_some(),
                group_count(&self.items) >= 2,
            ),
            ctx,
        );
        let build = |v: &Option<AnyView<State>>, ctx: &mut BuildCtx<'_>| {
            v.as_ref().map(|v| frust::authoring::build_child(v, ctx))
        };
        let mut widget = CommandPaletteWidget {
            input,
            input_ink: LABEL_INK,
            query_ink: LABEL_INK,
            footer: build(&self.footer, ctx),
            empty: build(&self.empty, ctx),
            preview: build(&self.preview, ctx),
            prompt: GlyphLabel::new(self.prompt.as_str()),
            prompt_icon: self.prompt_icon.as_ref().map(icon_path),
            prompt_size: Size::ZERO,
            items: Vec::new(),
            rows: Vec::new(),
            captions: Vec::new(),
            caption_sizes: Vec::new(),
            caption_tones: Vec::new(),
            lines: Vec::new(),
            display: Vec::new(),
            has_marks: false,
            on_select: frust::authoring::erase_callback_arg(&self.on_select),
            on_select_with: self
                .on_select_with
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            on_key: self.on_key.as_ref().map(erase_key_hook),
            on_highlight: self
                .on_highlight
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            controlled: self.highlighted,
            internal: None,
            reported: None,
            max_height: self.max_height,
            width: self.width,
            max_width: self.max_width,
            preview_width: self.preview_width,
            row_height: self.row_height,
            row_h: self.row_height,
            top_offset: self.top_offset,
            section_dividers: self.section_dividers,
            dismissable: self.dismissable,
            on_close: self.on_close.clone(),
            last_seen_dismiss: self.dismiss_signal.as_ref().map(|s| s.get()).unwrap_or(0),
            dismiss_signal: self.dismiss_signal.clone(),
            panel: Rect::ZERO,
            input_rect: Rect::ZERO,
            row_rects: Vec::new(),
            caption_rects: Vec::new(),
            viewport: Rect::ZERO,
            footer_rect: Rect::ZERO,
            preview_shown: false,
            preview_rect: Rect::ZERO,
            overflow: 0.0,
            scroll_y: 0.0,
            reveal_pending: true,
            phase: Phase::Enter,
            driver: None,
            autofocused: false,
            pressed_row: None,
            list_down: false,
            panning: false,
            down_start: Point::ZERO,
            last_pan: Point::ZERO,
            hover_row: None,
            scrim_captured: false,
        };
        widget.set_items(&self.items);
        widget
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut CommandPaletteWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        // The next field takes the ink the last layout resolved (module docs'
        // Query ink); the previous one is described by the ink it was built with.
        let prev_input = input_view::<State>(
            &prev.query,
            &prev.placeholder,
            prev.on_query.clone(),
            element.input_ink,
            prev.on_select_with.is_some(),
            group_count(&prev.items) >= 2,
        );
        let next_input = input_view::<State>(
            &self.query,
            &self.placeholder,
            self.on_query.clone(),
            element.query_ink,
            self.on_select_with.is_some(),
            group_count(&self.items) >= 2,
        );
        flags |= frust::authoring::rebuild_child(&prev_input, &next_input, &mut element.input, ctx);
        element.input_ink = element.query_ink;
        flags |= reconcile_view_slot(
            prev.footer.as_ref(),
            self.footer.as_ref(),
            &mut element.footer,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.empty.as_ref(),
            self.empty.as_ref(),
            &mut element.empty,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.preview.as_ref(),
            self.preview.as_ref(),
            &mut element.preview,
            ctx,
        );

        if prev.items != self.items {
            element.set_items(&self.items);
            // Rows reconcile by position, so an armed press or a hover may
            // now name another row: both end here.
            element.pressed_row = None;
            element.hover_row = None;
            element.scroll_y = 0.0;
            element.reveal_pending = true;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.highlighted != self.highlighted {
            element.controlled = self.highlighted;
            // A highlight the palette reported from a hover is already on
            // screen; scrolling to it would jump the list under the pointer.
            let from_hover = matches!(
                (element.reported, self.highlighted),
                (Some((r, false)), Some(h)) if r == h
            );
            if self.highlighted.is_some() && !from_hover {
                element.reveal_pending = true;
                flags |= ChangeFlags::LAYOUT;
            }
            flags |= ChangeFlags::PAINT;
        }
        if prev.max_height != self.max_height
            || prev.width != self.width
            || prev.max_width != self.max_width
            || prev.preview_width != self.preview_width
        {
            element.max_height = self.max_height;
            element.width = self.width;
            element.max_width = self.max_width;
            element.preview_width = self.preview_width;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.row_height != self.row_height || prev.top_offset != self.top_offset {
            element.row_height = self.row_height;
            element.top_offset = self.top_offset;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.section_dividers != self.section_dividers {
            element.section_dividers = self.section_dividers;
            flags |= ChangeFlags::PAINT;
        }
        if prev.prompt != self.prompt || !same_icon(&prev.prompt_icon, &self.prompt_icon) {
            element.prompt = GlyphLabel::new(self.prompt.as_str());
            element.prompt_icon = self.prompt_icon.as_ref().map(icon_path);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        element.dismissable = self.dismissable;
        element.on_select = frust::authoring::erase_callback_arg(&self.on_select);
        element.on_select_with = self
            .on_select_with
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        element.on_key = self.on_key.as_ref().map(erase_key_hook);
        element.on_highlight = self
            .on_highlight
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        element.on_close = self.on_close.clone();
        // A new/changed dismiss-signal identity resets the last-seen generation
        // to its current value, so swapping in a fresh cell never misfires an
        // exit from a stale comparison.
        let signal_changed = self.dismiss_signal.as_ref().map(Rc::as_ptr)
            != element.dismiss_signal.as_ref().map(Rc::as_ptr);
        if signal_changed {
            element.last_seen_dismiss = self.dismiss_signal.as_ref().map(|s| s.get()).unwrap_or(0);
        }
        element.dismiss_signal = self.dismiss_signal.clone();
        flags
    }

    fn teardown(&self, element: &mut CommandPaletteWidget, ctx: &mut BuildCtx<'_>) {
        let input = input_view::<State>(
            &self.query,
            &self.placeholder,
            self.on_query.clone(),
            element.input_ink,
            self.on_select_with.is_some(),
            group_count(&self.items) >= 2,
        );
        frust::authoring::teardown_child(&input, &mut element.input, ctx);
        for (view, pod) in [
            (&self.footer, &mut element.footer),
            (&self.empty, &mut element.empty),
            (&self.preview, &mut element.preview),
        ] {
            if let (Some(v), Some(p)) = (view, pod.as_mut()) {
                frust::authoring::teardown_child(v, p, ctx);
            }
        }
    }
}

/// The colours a paint pass resolves once.
#[derive(Clone, Copy)]
struct Inks {
    label: Color,
    muted: Color,
    hover: Color,
    divider: Color,
}

/// Paint one row's content inside `r` (absolute space).
fn paint_row(
    row: &Row,
    r: Rect,
    has_marks: bool,
    inks: Inks,
    theme: Option<&Theme>,
    scene: &mut dyn PaintScene,
) {
    let mid = r.y0 + r.height() / 2.0;
    let mut x = r.x0 + ROW_PAD_X;
    if has_marks {
        match &row.mark {
            Mark::None => {}
            Mark::Glyph { run, size } => run.paint(
                Point::new(x + (MARK_W - size.width) / 2.0, mid - size.height / 2.0),
                scene,
            ),
            Mark::Icon(path) => scene.fill_path(
                Point::new(x, mid - MARK_W / 2.0),
                path,
                &Brush::Solid(
                    row.mark_tone
                        .map_or(inks.muted, |tone| resolve_tone(theme, tone)),
                ),
            ),
        }
        x += MARK_W + MARK_GAP;
    }
    row.label
        .paint(Point::new(x, mid - row.label_size.height / 2.0), scene);
    if let Some(detail) = &row.detail {
        let dx = x + row.label_size.width + DETAIL_GAP;
        detail.paint(Point::new(dx, mid - row.detail_size.height / 2.0), scene);
    }
    let mut right = r.x1 - ROW_PAD_X;
    let keys = row.keys.as_ref().filter(|_| row.keys_size.width > 0.0);
    let keys_at = keys.map(|_| {
        right -= row.keys_size.width;
        let at = Point::new(right, mid - row.keys_size.height / 2.0);
        right -= TRAIL_GAP;
        at
    });
    if let Some(hint) = &row.hint {
        hint.paint(
            Point::new(
                right - row.hint_size.width,
                mid - row.hint_size.height / 2.0,
            ),
            scene,
        );
    }
    if let (Some(keys), Some(at)) = (keys, keys_at) {
        keys.paint(at, theme, scene);
    }
}

impl CommandPaletteWidget {
    /// Whether the query field holds a live IME composition; false when the
    /// field cannot be reached.
    fn field_is_composing(&self) -> bool {
        (self.input.widget() as &dyn std::any::Any)
            .downcast_ref::<TextInputWidget>()
            .is_some_and(TextInputWidget::is_composing)
    }

    fn begin_exit(&mut self) {
        if matches!(self.phase, Phase::Enter | Phase::Shown) {
            self.phase = Phase::Exit;
            self.driver = None;
        }
    }

    /// Advance the enter/exit phase machine — see [`crate::dialog`]'s
    /// `advance` (identical shape; the palette's `0.96` scale start and faster
    /// exit are the only differences).
    fn advance(&mut self, now: FrameTime, enter: Timing, exit: Timing) -> (f64, f32, bool) {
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
                let p = adv.value;
                let scale = ENTER_SCALE_START + (1.0 - ENTER_SCALE_START) * p;
                (scale, p.clamp(0.0, 1.0) as f32, !adv.done)
            }
            Phase::Shown => (1.0, 1.0, false),
            Phase::Exit => {
                let adv = self
                    .driver
                    .get_or_insert_with(|| make_driver(exit).0)
                    .advance(now);
                let q = adv.value.clamp(0.0, 1.0);
                let scale = 1.0 - (1.0 - ENTER_SCALE_START) * q;
                if adv.done {
                    self.phase = Phase::Dismissed;
                    self.driver = None;
                    if let Some(on_close) = &self.on_close {
                        on_close();
                    }
                }
                (scale, (1.0 - q) as f32, !adv.done)
            }
            Phase::Dismissed => (ENTER_SCALE_START, 0.0, false),
        }
    }

    /// `r` (local space at scroll offset zero) where it sits on screen.
    fn scrolled(&self, r: Rect) -> Rect {
        Rect::new(r.x0, r.y0 - self.scroll_y, r.x1, r.y1 - self.scroll_y)
    }

    /// The result row containing `pos` (local space) inside the list
    /// viewport, if any.
    fn row_at(&self, pos: Point) -> Option<usize> {
        if !self.viewport.contains(pos) {
            return None;
        }
        let content = Point::new(pos.x, pos.y + self.scroll_y);
        self.row_rects.iter().position(|r| r.contains(content))
    }

    /// The enabled result row containing `pos`, if any.
    fn enabled_row_at(&self, pos: Point) -> Option<usize> {
        self.row_at(pos).filter(|&i| self.item_enabled(i))
    }

    fn item_enabled(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(|r| r.enabled)
    }

    /// The first enabled item in display order.
    fn first_enabled(&self) -> Option<usize> {
        self.display.iter().copied().find(|&i| self.item_enabled(i))
    }

    /// The last enabled item in display order.
    fn last_enabled(&self) -> Option<usize> {
        self.display
            .iter()
            .rev()
            .copied()
            .find(|&i| self.item_enabled(i))
    }

    /// The highlighted item: the caller's index when controlled (if it names
    /// an item), else the widget's own (if it names an enabled item).
    fn highlight(&self) -> Option<usize> {
        match self.controlled {
            Some(i) => (i < self.items.len()).then_some(i),
            None => self.internal.filter(|&i| self.item_enabled(i)),
        }
    }

    fn display_pos(&self, item: usize) -> Option<usize> {
        self.display.iter().position(|&i| i == item)
    }

    /// The next enabled item from `from` one step in `dir`, wrapping; with no
    /// valid `from`, the first (or last) enabled item.
    fn step(&self, from: Option<usize>, dir: isize) -> Option<usize> {
        let n = self.display.len() as isize;
        let Some(start) = from.and_then(|i| self.display_pos(i)) else {
            return if dir > 0 {
                self.first_enabled()
            } else {
                self.last_enabled()
            };
        };
        (1..=n)
            .map(|k| self.display[(start as isize + dir * k).rem_euclid(n) as usize])
            .find(|&i| self.item_enabled(i))
    }

    /// The enabled item about one visible page from `from` in `dir`, without
    /// wrapping: the nearest enabled item at or before the target (never
    /// `from` itself), else the nearest one past it. `None` when no enabled
    /// item lies that way, so the highlight stays put.
    fn page(&self, from: Option<usize>, dir: isize) -> Option<usize> {
        let n = self.display.len() as isize;
        if n == 0 {
            return None;
        }
        let per_page = ((self.viewport.height() / self.row_h).floor() as isize).max(1);
        let current = from.and_then(|i| self.display_pos(i)).map(|p| p as isize);
        let start = current.unwrap_or(if dir > 0 { 0 } else { n - 1 });
        let target = (start + dir * per_page).clamp(0, n - 1);
        let enabled_at = |p: isize| {
            let i = self.display[p as usize];
            self.item_enabled(i).then_some(i)
        };
        // Back from the target toward the start; the start row is a candidate
        // only when nothing is highlighted yet.
        let stop = if current.is_some() {
            start
        } else {
            start - dir
        };
        let mut p = target;
        while p != stop {
            if let Some(i) = enabled_at(p) {
                return Some(i);
            }
            p -= dir;
        }
        let mut p = target + dir;
        while (0..n).contains(&p) {
            if let Some(i) = enabled_at(p) {
                return Some(i);
            }
            p += dir;
        }
        None
    }

    /// The first enabled item of the next (`dir > 0`) or previous group after
    /// the highlight's, wrapping and skipping groups with no enabled row. The
    /// leading ungrouped rows count as a group. `None` with fewer than two
    /// groups or no enabled row in another group.
    fn group_jump(&self, from: Option<usize>, dir: isize) -> Option<usize> {
        let groups = self.groups();
        let n = groups.len() as isize;
        if n < 2 {
            return None;
        }
        let current = from.and_then(|i| groups.iter().position(|g| g.contains(&i)));
        let first = |g: &Vec<usize>| g.iter().copied().find(|&i| self.item_enabled(i));
        let Some(start) = current else {
            let mut order: Vec<&Vec<usize>> = groups.iter().collect();
            if dir < 0 {
                order.reverse();
            }
            return order.into_iter().find_map(first);
        };
        (1..n)
            .map(|k| &groups[(start as isize + dir * k).rem_euclid(n) as usize])
            .find_map(first)
    }

    /// The item indices of each group in display order; the leading ungrouped
    /// rows form the first group.
    fn groups(&self) -> Vec<Vec<usize>> {
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut open = false;
        for line in &self.lines {
            match *line {
                LineKind::Caption(_) => {
                    groups.push(Vec::new());
                    open = true;
                }
                LineKind::Item(i) => {
                    if !open {
                        if groups.is_empty() {
                            groups.push(Vec::new());
                        }
                        open = true;
                    }
                    if let Some(g) = groups.last_mut() {
                        g.push(i);
                    }
                }
            }
        }
        groups
    }

    fn set_scroll_y(&mut self, value: f64) {
        self.scroll_y = value.clamp(0.0, self.overflow);
    }

    /// Scroll the least amount that shows item `i`'s whole row (and its
    /// caption, when it opens a group).
    fn reveal(&mut self, i: usize) {
        let Some(row) = self.row_rects.get(i).copied() else {
            return;
        };
        if self.overflow <= 0.0 {
            return;
        }
        let top_edge = self.viewport.y0;
        let mut top = row.y0 - top_edge;
        if let Some(pos) = self.lines.iter().position(|l| *l == LineKind::Item(i))
            && pos > 0
            && let LineKind::Caption(c) = self.lines[pos - 1]
            && let Some(caption) = self.caption_rects.get(c)
        {
            top = caption.y0 - top_edge;
        }
        let bottom = row.y1 - top_edge;
        let view_h = self.viewport.height();
        if top < self.scroll_y {
            self.set_scroll_y(top);
        } else if bottom > self.scroll_y + view_h {
            self.set_scroll_y(bottom - view_h);
        }
    }

    /// Move the highlight to `i`: the widget's own highlight moves (and, for
    /// a key, scrolls into view) unless controlled; `on_highlight` hears it.
    fn move_highlight(&mut self, ctx: &mut EventCtx, i: usize, reveal: bool) {
        if self.highlight() == Some(i) {
            return;
        }
        if self.controlled.is_none() {
            self.internal = Some(i);
            if reveal {
                self.reveal(i);
            }
        }
        self.reported = Some((i, reveal));
        if let Some(cb) = self.on_highlight.as_mut() {
            cb(ctx, i);
        }
        ctx.request_redraw();
    }

    /// Activate item `i`: highlight it and fire `on_select` (or
    /// `on_select_with`, with the held modifiers, when set).
    fn activate(&mut self, ctx: &mut EventCtx, i: usize) {
        if self.controlled.is_none() {
            self.internal = Some(i);
        }
        let modifiers = ctx.modifiers();
        if let Some(cb) = self.on_select_with.as_mut() {
            cb(ctx, (i, modifiers));
        } else {
            (self.on_select)(ctx, i);
        }
        ctx.request_redraw();
    }

    /// A navigation key (see [`is_nav_key`]) the field declined.
    fn nav_key(&mut self, ctx: &mut EventCtx, key: &KeyEvent) -> EventResult {
        let Key::Named(named) = &key.key else {
            return EventResult::Ignored;
        };
        let current = self.highlight();
        let next = match named {
            NamedKey::ArrowDown => self.step(current, 1),
            NamedKey::ArrowUp => self.step(current, -1),
            NamedKey::Home => self.first_enabled(),
            NamedKey::End => self.last_enabled(),
            NamedKey::PageDown => self.page(current, 1),
            NamedKey::PageUp => self.page(current, -1),
            NamedKey::Enter => {
                if let Some(i) = current.filter(|&i| self.item_enabled(i)) {
                    self.activate(ctx, i);
                }
                return EventResult::Handled;
            }
            _ => return EventResult::Ignored,
        };
        if let Some(i) = next {
            self.move_highlight(ctx, i, true);
        }
        // Answered even at an end, so the key never reaches the page below.
        EventResult::Handled
    }

    /// Whether `event` is the `Down` half of a scrim-dismiss gesture (outside
    /// both the input row and every result row) — see the [module docs](self)'s
    /// focus note. Used to guard the first-event autofocus so an outside tap's
    /// `Down` never flashes the keyboard up only for its `Up` to dismiss it.
    fn is_scrim_down(&self, event: &InputEvent) -> bool {
        let InputEvent::Pointer(p) = event else {
            return false;
        };
        p.phase == PointerPhase::Down
            && !self.input_rect.contains(p.position)
            && self.row_at(p.position).is_none()
    }

    /// Route a synthetic tap into the input to claim focus on the first
    /// (non-scrim-dismiss) event when the appear request has not focused it —
    /// see the [module docs](self)'s focus note.
    /// Uses a Down+Up through [`frust::authoring::route_event_single`] so the input's
    /// capture is cleanly released and the focus request propagates up the
    /// modal chain.
    fn autofocus_input(&mut self, ctx: &mut EventCtx) {
        // A point just inside the input pod's own bounds (its origin is offset
        // past the prompt glyph), so `route_event_single` actually routes into it.
        let target = Point::new(
            self.input.origin().x + 2.0,
            self.input.origin().y + INPUT_ROW_H / 2.0,
        );
        let down = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Down,
            position: target,
            button: PointerButton::Primary,
        });
        let up = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Up,
            position: target,
            button: PointerButton::Primary,
        });
        frust::authoring::route_event_single(&mut self.input, ctx, &down);
        frust::authoring::route_event_single(&mut self.input, ctx, &up);
    }

    /// The footer, empty and preview pods that are on screen, in paint order.
    fn shown_slots_mut(&mut self) -> impl Iterator<Item = &mut ChildPod> {
        let empty_shown = self.items.is_empty();
        let preview_shown = self.preview_shown;
        self.empty
            .as_mut()
            .filter(|_| empty_shown)
            .into_iter()
            .chain(self.preview.as_mut().filter(|_| preview_shown))
            .chain(self.footer.as_mut())
    }

    /// Offer `event` to the shown slots; the first to handle it wins.
    fn route_slots(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        for pod in self.shown_slots_mut() {
            if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                return EventResult::Handled;
            }
        }
        EventResult::Ignored
    }

    fn end_list_gesture(&mut self) {
        self.pressed_row = None;
        self.list_down = false;
        self.panning = false;
    }

    fn scroll(&mut self, ctx: &mut EventCtx, position: Point, delta: &ScrollDelta) -> EventResult {
        if self.overflow <= 0.0 || !self.viewport.contains(position) {
            return EventResult::Ignored;
        }
        let dy = match delta {
            ScrollDelta::Lines(_, y) => y * WHEEL_LINE_PX,
            ScrollDelta::Pixels(_, y) => *y,
        };
        if dy == 0.0 {
            return EventResult::Ignored;
        }
        self.set_scroll_y(self.scroll_y + dy);
        ctx.request_redraw();
        EventResult::Handled
    }

    fn pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent, event: &InputEvent) -> EventResult {
        match p.phase {
            PointerPhase::Down => {
                if self.input_rect.contains(p.position) {
                    return frust::authoring::route_event_single(&mut self.input, ctx, event);
                }
                // The palette is modal: it swallows a secondary press like
                // every other one, but arms neither a row press nor the scrim
                // dismiss from it.
                if !presses(p) {
                    return EventResult::Handled;
                }
                if self.route_slots(ctx, event) == EventResult::Handled {
                    return EventResult::Handled;
                }
                if self.viewport.contains(p.position) && !self.items.is_empty() {
                    let hit = self.enabled_row_at(p.position);
                    if hit.is_some() || self.overflow > 0.0 {
                        self.list_down = true;
                        self.panning = false;
                        self.down_start = p.position;
                        self.last_pan = p.position;
                        self.pressed_row = hit;
                        ctx.capture_pointer();
                        ctx.request_redraw();
                        return EventResult::Handled;
                    }
                }
                // Outside the panel (or the panel background): the modal barrier.
                self.scrim_captured = true;
                ctx.capture_pointer();
                EventResult::Handled
            }
            PointerPhase::Move => {
                if self.list_down {
                    if self.panning {
                        // Finger down reveals earlier rows: the offset decreases.
                        let dy = p.position.y - self.last_pan.y;
                        self.last_pan = p.position;
                        self.set_scroll_y(self.scroll_y - dy);
                        ctx.request_redraw();
                    } else if self.overflow > 0.0
                        && (p.position.y - self.down_start.y).abs() > TOUCH_SLOP
                    {
                        // Crossed the slop: a pan, and the release selects nothing.
                        self.panning = true;
                        self.pressed_row = None;
                        self.last_pan = p.position;
                        ctx.request_redraw();
                    }
                    return EventResult::Handled;
                }
                if self.scrim_captured {
                    return EventResult::Handled;
                }
                if self.route_slots(ctx, event) == EventResult::Handled {
                    self.hover_row = None;
                    return EventResult::Handled;
                }
                let hit = self.enabled_row_at(p.position);
                if hit.is_some() {
                    ctx.claim_hover();
                }
                if hit != self.hover_row {
                    self.hover_row = hit;
                    if let Some(i) = hit {
                        self.move_highlight(ctx, i, false);
                    }
                }
                EventResult::Ignored
            }
            PointerPhase::Up => {
                if self.list_down {
                    if !self.panning
                        && let Some(i) = self.pressed_row
                        && self.enabled_row_at(p.position) == Some(i)
                    {
                        self.activate(ctx, i);
                    }
                    self.end_list_gesture();
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                if self.scrim_captured {
                    let outside = !self.panel.contains(p.position);
                    if self.dismissable && outside {
                        self.begin_exit();
                    }
                    self.scrim_captured = false;
                    return EventResult::Handled;
                }
                EventResult::Ignored
            }
            PointerPhase::Cancel => {
                // Cancel never touches state — just clear the in-flight flags.
                self.end_list_gesture();
                self.scrim_captured = false;
                EventResult::Handled
            }
        }
    }
}

/// `r` (local space) offset by `o` as an accesskit rect.
fn access_rect(o: Point, r: Rect) -> frust::accesskit::Rect {
    frust::accesskit::Rect {
        x0: o.x + r.x0,
        y0: o.y + r.y0,
        x1: o.x + r.x1,
        y1: o.y + r.y1,
    }
}

impl Widget for CommandPaletteWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve owned styles up front so the immutable theme borrow of `ctx`
        // ends before the mutable text-layout calls below. Each family is its
        // type-scale role's (see the module docs' Typeface section).
        let (prompt_style, label_style, detail_style, hint_style, caption_style, accent, ink) = {
            let theme = Theme::from_layout_ctx(ctx);
            let prompt_family =
                theme.map_or_else(display_face, |t| t.type_scale.headline_small.family.clone());
            let label_family =
                theme.map_or_else(ui_face, |t| t.type_scale.body_large.family.clone());
            let hint_family =
                theme.map_or_else(ui_face, |t| t.type_scale.body_small.family.clone());
            let muted = resolve_muted(theme);
            (
                palette_style(
                    prompt_family,
                    PROMPT_SIZE,
                    FontWeight::BOLD,
                    resolve_ring(theme),
                ),
                palette_style(
                    label_family.clone(),
                    LABEL_SIZE,
                    FontWeight::REGULAR,
                    resolve_label(theme),
                ),
                palette_style(label_family, LABEL_SIZE, FontWeight::REGULAR, muted),
                palette_style(hint_family.clone(), HINT_SIZE, FontWeight::REGULAR, muted),
                palette_style(hint_family, HINT_SIZE, FontWeight::MEDIUM, muted),
                resolve_ring(theme),
                resolve_label(theme),
            )
        };
        // The query field's ink, applied at the next rebuild when it changed
        // (see the module docs' Query ink section and `paint`).
        self.query_ink = ink;
        let area_w = finite_or_zero(bc.max().width);
        let area_h = finite_or_zero(bc.max().height);
        let bounded_h = bc.max().height.is_finite();

        let panel_w = match self.width {
            Some(w) => w.min(area_w),
            None => area_w.min(self.max_width),
        }
        .max(0.0);

        // Prompt text or icon.
        self.prompt_size = if self.prompt_icon.is_some() {
            Size::new(MARK_W, MARK_W)
        } else {
            self.prompt.layout(ctx, &prompt_style, None)
        };
        let prompt_gap = if self.prompt_size.width > 0.0 {
            PROMPT_GAP
        } else {
            0.0
        };

        // Input field: fills the row minus the prompt + paddings.
        let input_x = ROW_PAD_X + self.prompt_size.width + prompt_gap;
        let input_w = (panel_w - input_x - ROW_PAD_X).max(0.0);
        self.input
            .layout_child(ctx, &BoxConstraints::tight(Size::new(input_w, INPUT_ROW_H)));

        // Horizontal split: the list, then the preview pane when it fits.
        let inner_w = (panel_w - 2.0 * PANEL_PAD).max(0.0);
        let preview_w = self.preview_width.min(inner_w);
        self.preview_shown = self.preview.is_some()
            && inner_w >= self.preview_width + PREVIEW_GAP + PREVIEW_MIN_LIST_WIDTH;
        let list_w = if self.preview_shown {
            (inner_w - preview_w - PREVIEW_GAP).max(0.0)
        } else {
            inner_w
        };

        // Result rows and captions. The hint and key caps take what
        // `fit_trailing` leaves them; the label and detail share the rest.
        let mark_w = if self.has_marks {
            MARK_W + MARK_GAP
        } else {
            0.0
        };
        for row in &mut self.rows {
            let hint_w = row
                .hint
                .as_mut()
                .map_or(0.0, |h| h.natural_width(ctx, &hint_style));
            row.keys_size = row.keys.as_mut().map_or(Size::ZERO, |k| k.measure(ctx));
            if let Mark::Glyph { run, size } = &mut row.mark {
                *size = run.layout_toned(ctx, &detail_style, row.mark_tone);
            }
            let label_w = row.label.natural_width(ctx, &label_style, accent);
            let row_w = list_w - 2.0 * ROW_PAD_X - mark_w;
            let (hint_max, keys_shown) = fit_trailing(row_w, label_w, hint_w, row.keys_size.width);
            row.hint_size = row
                .hint
                .as_mut()
                .map_or(Size::ZERO, |h| h.layout(ctx, &hint_style, hint_max));
            if !keys_shown {
                row.keys_size = Size::ZERO;
            }
            let trailing: f64 = [row.hint_size.width, row.keys_size.width]
                .iter()
                .filter(|w| **w > 0.0)
                .map(|w| TRAIL_GAP + w)
                .sum();
            let mut room = row_w - trailing;
            let detail_w = row
                .detail
                .as_mut()
                .map_or(0.0, |d| d.natural_width(ctx, &detail_style));
            let (label_max, detail_max) =
                if detail_w > 0.0 && room - DETAIL_GAP < label_reserve(label_w) {
                    // Not even the gap before a detail fits beside the label.
                    (share_width(room, label_w, 0.0).0, Some(0.0))
                } else {
                    if detail_w > 0.0 {
                        room -= DETAIL_GAP;
                    }
                    share_width(room, label_w, detail_w)
                };
            row.label_size = row.label.layout(ctx, &label_style, accent, label_max);
            row.detail_size = row
                .detail
                .as_mut()
                .map_or(Size::ZERO, |d| d.layout(ctx, &detail_style, detail_max));
        }
        self.row_h = self
            .rows
            .iter()
            .fold(self.row_height, |h, row| h.max(row.text_height()));
        let row_h = self.row_h;
        for ((caption, size), tone) in self
            .captions
            .iter_mut()
            .zip(&mut self.caption_sizes)
            .zip(&self.caption_tones)
        {
            *size = caption.layout_toned(ctx, &caption_style, *tone);
        }

        // Vertical budget: the panel stops at `max_height`; the body scrolls.
        let footer_size = self.footer.as_mut().map(|p| {
            let w = (inner_w - 2.0 * ROW_PAD_X).max(0.0);
            p.layout_child(ctx, &BoxConstraints::loose(Size::new(w, area_h)))
        });
        let footer_h =
            footer_size.map_or(0.0, |s| (s.height + 2.0 * FOOTER_PAD_Y).max(FOOTER_MIN_H));
        let default_cap = if bounded_h {
            area_h * DEFAULT_MAX_HEIGHT_FRACTION
        } else {
            f64::INFINITY
        };
        let area_cap = if bounded_h { area_h } else { f64::INFINITY };
        let max_panel_h = self.max_height.unwrap_or(default_cap).min(area_cap);
        let max_body = (max_panel_h - 2.0 * PANEL_PAD - INPUT_ROW_H - footer_h).max(0.0);

        let mut tops = Vec::with_capacity(self.lines.len());
        let mut content_h = 0.0;
        for line in &self.lines {
            tops.push(content_h);
            content_h += match line {
                LineKind::Caption(_) => CAPTION_H,
                LineKind::Item(_) => row_h,
            };
        }
        let empty_size = if self.items.is_empty() {
            self.empty
                .as_mut()
                .map(|p| p.layout_child(ctx, &BoxConstraints::loose(Size::new(list_w, max_body))))
        } else {
            None
        };
        let preview_size = if self.preview_shown {
            self.preview.as_mut().map(|p| {
                let bc =
                    BoxConstraints::new(Size::new(preview_w, 0.0), Size::new(preview_w, max_body));
                p.layout_child(ctx, &bc)
            })
        } else {
            None
        };
        let body_content = if self.items.is_empty() {
            empty_size.map_or(0.0, |s| s.height)
        } else {
            content_h
        };
        let body_h = body_content
            .max(preview_size.map_or(0.0, |s| s.height))
            .min(max_body);

        let panel_h = PANEL_PAD * 2.0 + INPUT_ROW_H + body_h + footer_h;
        let panel_x = ((area_w - panel_w) / 2.0).max(0.0);
        let panel_y = match self.top_offset {
            // An unbounded area has no bottom edge to stay above.
            Some(px) if !bounded_h => px.max(0.0),
            Some(px) => px.clamp(0.0, (area_h - panel_h).max(0.0)),
            None => ((area_h - panel_h) * TOP_FRACTION).max(0.0),
        };
        self.panel = Rect::new(panel_x, panel_y, panel_x + panel_w, panel_y + panel_h);
        self.input_rect = Rect::new(
            panel_x + PANEL_PAD,
            panel_y + PANEL_PAD,
            panel_x + panel_w - PANEL_PAD,
            panel_y + PANEL_PAD + INPUT_ROW_H,
        );
        self.input
            .set_origin(Point::new(self.input_rect.x0 + input_x, self.input_rect.y0));

        let body_top = self.input_rect.y1;
        let list_x0 = panel_x + PANEL_PAD;
        let list_x1 = list_x0 + list_w;
        self.viewport = Rect::new(list_x0, body_top, list_x1, body_top + body_h);
        self.row_rects = vec![Rect::ZERO; self.items.len()];
        self.caption_rects = vec![Rect::ZERO; self.captions.len()];
        for (line, top) in self.lines.iter().zip(tops) {
            let (h, slot) = match *line {
                LineKind::Caption(c) => (CAPTION_H, self.caption_rects.get_mut(c)),
                LineKind::Item(i) => (row_h, self.row_rects.get_mut(i)),
            };
            if let Some(slot) = slot {
                *slot = Rect::new(list_x0, body_top + top, list_x1, body_top + top + h);
            }
        }
        self.overflow = if self.items.is_empty() {
            0.0
        } else {
            (content_h - body_h).max(0.0)
        };
        self.scroll_y = self.scroll_y.clamp(0.0, self.overflow);
        if self.reveal_pending {
            self.reveal_pending = false;
            if let Some(i) = self.highlight() {
                self.reveal(i);
            }
        }

        if let (Some(p), Some(s)) = (self.empty.as_mut(), empty_size) {
            p.set_origin(Point::new(list_x0 + (list_w - s.width) / 2.0, body_top));
        }
        self.preview_rect = if self.preview_shown {
            let x = list_x1 + PREVIEW_GAP;
            if let Some(p) = self.preview.as_mut() {
                p.set_origin(Point::new(x, body_top));
            }
            Rect::new(x, body_top, x + preview_w, body_top + body_h)
        } else {
            Rect::ZERO
        };
        self.footer_rect = match footer_size {
            Some(s) => {
                let top = body_top + body_h;
                if let Some(p) = self.footer.as_mut() {
                    p.set_origin(Point::new(
                        list_x0 + ROW_PAD_X,
                        top + (footer_h - s.height) / 2.0,
                    ));
                }
                Rect::new(list_x0, top, list_x0 + inner_w, top + footer_h)
            }
            None => Rect::ZERO,
        };

        bc.constrain(Size::new(area_w, area_h))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // Observe a routed back-press dismiss-signal bump (see the
        // [module docs](self)'s Dismissable section and `BackPolicy`'s
        // observation seam): the navigator flags only `PAINT` dirty on a
        // `DismissAnimated` back request, so this is the one place the widget
        // can notice it and stage the same animated exit a scrim/Escape
        // cancel does.
        if let Some(generation) = self.dismiss_signal.as_ref().map(|s| s.get())
            && generation != self.last_seen_dismiss
        {
            self.last_seen_dismiss = generation;
            self.begin_exit();
        }
        // The widget the pointer left gets no event: self-correct.
        if !ctx.is_hovered() {
            self.hover_row = None;
        }
        // The query field still carries an ink the theme no longer resolves
        // to: owe the rebuild that restyles it (module docs' Query ink).
        if self.query_ink != self.input_ink {
            frust::authoring::mark_pending_result_flush();
            ctx.request_frame();
        }

        let theme = Theme::from_paint_ctx(ctx);
        let (enter, exit) = resolve_timings(theme);
        let (scale, scrim_frac, animating) = self.advance(ctx.frame_time(), enter, exit);
        let origin_v = ctx.origin().to_vec2();
        let inks = Inks {
            label: resolve_label(theme),
            muted: resolve_muted(theme),
            hover: resolve_hover(theme),
            divider: resolve_divider(theme),
        };

        // Scrim — its own fade, never scaled with the panel.
        let scrim = with_alpha(resolve_scrim(theme), SCRIM_ALPHA * scrim_frac);
        scene.fill_rect(ctx.origin(), ctx.size(), scrim);

        // Panel scales about its own center.
        let panel_origin = ctx.origin() + self.panel.origin().to_vec2();
        let panel_size = self.panel.size();
        let center = panel_origin + Vec2::new(panel_size.width / 2.0, panel_size.height / 2.0);
        let transform = Affine::translate((center.x, center.y))
            * Affine::scale(scale)
            * Affine::translate((-center.x, -center.y));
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

        // Amber ring.
        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, panel_size), radius);
        let path = rr.to_path(PATH_TOLERANCE);
        scene.stroke_path(
            panel_origin,
            &path,
            RING_WIDTH,
            &Brush::Solid(with_alpha(resolve_ring(theme), RING_ALPHA)),
        );

        // Prompt text or icon, vertically centered in the input row.
        let prompt_origin = Point::new(
            self.input_rect.x0 + ROW_PAD_X,
            self.input_rect.y0 + (INPUT_ROW_H - self.prompt_size.height) / 2.0,
        ) + origin_v;
        match &self.prompt_icon {
            Some(path) => {
                scene.fill_path(prompt_origin, path, &Brush::Solid(resolve_ring(theme)));
            }
            None => self.prompt.paint(prompt_origin, scene),
        }

        // The input field.
        self.input.paint_child(ctx, scene);

        // The result list, clipped to its viewport and offset by the scroll.
        let theme = Theme::from_paint_ctx(ctx);
        let vp = self.viewport;
        if !self.lines.is_empty() && vp.height() > 0.0 {
            scene.push_clip(ctx.origin() + vp.origin().to_vec2(), vp.size());
            let highlight = self.highlight();
            for line in &self.lines {
                let local = match *line {
                    LineKind::Caption(c) => self.caption_rects.get(c),
                    LineKind::Item(i) => self.row_rects.get(i),
                };
                let Some(local) = local.copied() else {
                    continue;
                };
                let r = self.scrolled(local);
                if r.y1 <= vp.y0 || r.y0 >= vp.y1 {
                    continue;
                }
                let abs = r + origin_v;
                match *line {
                    LineKind::Caption(c) => {
                        if self.section_dividers && c > 0 {
                            let line = Size::new(abs.width(), DIVIDER_W);
                            scene.fill_rect(abs.origin(), line, inks.divider);
                        }
                        let size = self.caption_sizes[c];
                        let at = Point::new(
                            abs.x0 + ROW_PAD_X,
                            abs.y0 + (CAPTION_H - size.height) / 2.0,
                        );
                        self.captions[c].paint(at, scene);
                    }
                    LineKind::Item(i) => {
                        if highlight == Some(i) {
                            scene.fill_rect(abs.origin(), abs.size(), inks.hover);
                        }
                        if self.pressed_row == Some(i) {
                            let wash = with_alpha(inks.label, PRESS_WASH_ALPHA);
                            scene.fill_rect(abs.origin(), abs.size(), wash);
                        }
                        let row = &self.rows[i];
                        if !row.enabled {
                            scene.push_layer(abs.origin(), abs.size(), DISABLED_ALPHA);
                        }
                        paint_row(row, abs, self.has_marks, inks, theme, scene);
                        if !row.enabled {
                            scene.pop_layer();
                        }
                    }
                }
            }
            scene.pop_clip();
        }

        // Dividers above the footer and beside the preview.
        if self.footer.is_some() {
            let f = self.footer_rect + origin_v;
            scene.fill_rect(f.origin(), Size::new(f.width(), DIVIDER_W), inks.divider);
        }
        if self.preview_shown {
            let x = self.preview_rect.x0 - PREVIEW_GAP / 2.0;
            scene.fill_rect(
                Point::new(x, self.preview_rect.y0) + origin_v,
                Size::new(DIVIDER_W, self.preview_rect.height()),
                inks.divider,
            );
        }
        if self.items.is_empty()
            && let Some(p) = self.empty.as_mut()
        {
            p.paint_child(ctx, scene);
        }
        if self.preview_shown
            && let Some(p) = self.preview.as_mut()
        {
            p.paint_child(ctx, scene);
        }
        if let Some(p) = self.footer.as_mut() {
            p.paint_child(ctx, scene);
        }

        scene.pop_transform();

        if animating || self.phase == Phase::Dismissed {
            ctx.request_frame();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // A broadcast is not user input, so it must not count as the "first
        // event pass" the autofocus latch below arms on — it only carries
        // deferred state-bearing callbacks down to whoever queued them, and a
        // routed accessibility action for one of this widget's own nodes.
        if event.is_broadcast() {
            frust::authoring::route_event_single(&mut self.input, ctx, event);
            for pod in [
                self.footer.as_mut(),
                self.empty.as_mut(),
                self.preview.as_mut(),
            ]
            .into_iter()
            .flatten()
            {
                frust::authoring::route_event_single(pod, ctx, event);
            }
            if let InputEvent::Semantics(routed) = event
                && routed.action == Action::Click
                && let Some(slot) = ctx.semantics_slot()
                && let Some(LineKind::Item(i)) = (slot as usize)
                    .checked_sub(FIRST_LINE_SLOT)
                    .and_then(|l| self.lines.get(l).copied())
                && self.item_enabled(i)
            {
                self.activate(ctx, i);
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        // The focus fallback: on the first event pass, a field the appear
        // request did not focus takes focus here — unless that very first
        // event is the `Down` half of a scrim-dismiss gesture (see the module
        // docs' focus note and `is_scrim_down`): claiming focus there would
        // flash the keyboard up only for the matching `Up` to dismiss it.
        if !self.autofocused {
            self.autofocused = true;
            if !self.input.holds_live_focus() && !self.is_scrim_down(event) {
                self.autofocus_input(ctx);
            }
        }

        // Focus-routed events (Key/Ime) go to the input — except Escape, which
        // cancels the palette when dismissable (a no-op, consumed, otherwise).
        // A navigation key the input declines moves the highlight.
        if event.is_focus_routed() {
            // The hook goes first, except while the field's input method owns
            // the keys of a live preedit. It had `&mut State`, so whatever it
            // answered may need rendering.
            if let InputEvent::Key(k) = event
                && !self.field_is_composing()
                && let Some(hook) = self.on_key.as_mut()
            {
                let answer = hook(ctx, k);
                ctx.request_redraw();
                if answer == KeyEventResult::Handled {
                    return EventResult::Handled;
                }
            }
            if let InputEvent::Key(k) = event
                && k.key == Key::Named(NamedKey::Escape)
            {
                if self.dismissable {
                    self.begin_exit();
                }
                return EventResult::Handled;
            }
            let result = frust::authoring::route_event_single(&mut self.input, ctx, event);
            if result == EventResult::Handled
                || self.route_slots(ctx, event) == EventResult::Handled
            {
                return EventResult::Handled;
            }
            if let InputEvent::Key(k) = event {
                if is_nav_key(k)
                    || (self.on_select_with.is_some() && k.key == Key::Named(NamedKey::Enter))
                {
                    return self.nav_key(ctx, k);
                }
                if let Some(dir) = is_group_key(k)
                    && self.groups().len() >= 2
                {
                    if let Some(i) = self.group_jump(self.highlight(), dir) {
                        self.move_highlight(ctx, i, true);
                    }
                    return EventResult::Handled;
                }
            }
            return result;
        }

        // A captured child gesture stays with that child.
        if self.input.is_active() {
            return frust::authoring::route_event_single(&mut self.input, ctx, event);
        }
        if self.shown_slots_mut().any(|p| p.is_active()) {
            return self.route_slots(ctx, event);
        }

        match event {
            InputEvent::Scroll { position, delta } => {
                if self.route_slots(ctx, event) == EventResult::Handled {
                    return EventResult::Handled;
                }
                self.scroll(ctx, *position, delta)
            }
            InputEvent::Pointer(p) => self.pointer(ctx, p, event),
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let o = ctx.origin();
        let vp = self.viewport;
        let highlight = self.highlight();
        ctx.push_container(
            Role::Dialog,
            |node| {
                node.set_modal();
                node.set_label("Command palette");
            },
            |ctx| {
                self.input.semantics_child(ctx);
                if !self.items.is_empty() {
                    ctx.push_container(
                        Role::ListBox,
                        |node| node.set_bounds(access_rect(o, vp)),
                        |ctx| {
                            for line in &self.lines {
                                match *line {
                                    LineKind::Caption(c) => {
                                        let r = self.scrolled(self.caption_rects[c]);
                                        ctx.push_node(Role::Heading, |node| {
                                            node.set_label(self.captions[c].content.as_str());
                                            node.set_bounds(access_rect(o, r));
                                        });
                                    }
                                    LineKind::Item(i) => {
                                        self.option_semantics(ctx, o, i, highlight == Some(i));
                                    }
                                }
                            }
                        },
                    );
                } else if let Some(p) = &self.empty {
                    p.semantics_child(ctx);
                }
                if self.preview_shown
                    && let Some(p) = &self.preview
                {
                    p.semantics_child(ctx);
                }
                if let Some(p) = &self.footer {
                    p.semantics_child(ctx);
                }
            },
        );
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.input);
        if self.items.is_empty()
            && let Some(p) = &self.empty
        {
            visitor(p);
        }
        if self.preview_shown
            && let Some(p) = &self.preview
        {
            visitor(p);
        }
        if let Some(p) = &self.footer {
            visitor(p);
        }
    }
}

impl CommandPaletteWidget {
    /// Publish item `i`'s option node. Its bounds are the visible part of its
    /// row (the hit target); a row scrolled fully out of view keeps its own
    /// rect and takes no synthesized tap, which would land on whatever lies
    /// at that point, but still answers a routed click.
    fn option_semantics(&self, ctx: &mut SemanticsCtx, o: Point, i: usize, selected: bool) {
        let item = &self.items[i];
        let row = self.scrolled(self.row_rects[i]);
        let visible = row.intersect(self.viewport);
        let reachable = visible.height() > 0.0 && visible.width() > 0.0;
        let bounds = if reachable { visible } else { row };
        let description = [
            item.detail.clone(),
            item.hint.clone(),
            (!item.hint_keys.is_empty()).then(|| KbdCaps::spoken(&item.hint_keys)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
        let publish = |ctx: &mut SemanticsCtx| {
            ctx.push_node(Role::ListBoxOption, |node| {
                node.set_label(item.label.as_str());
                if !description.is_empty() {
                    node.set_description(description.as_str());
                }
                node.set_selected(selected);
                if item.enabled {
                    node.add_action(Action::Click);
                } else {
                    node.set_disabled();
                }
                node.set_bounds(access_rect(o, bounds));
            });
        };
        if reachable {
            publish(ctx);
        } else {
            ctx.without_tap_fallback(publish);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::NavigatorView;
    use frust::authoring::{KeyEvent, Modifiers, any as core_any};
    use frust_core::RenderRoot;
    use frust_widgets::navigator;
    use std::any::Any;
    use std::cell::{Cell, RefCell};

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

    fn char_key(c: &str) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Character(c.to_string()),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn items(n: usize) -> Vec<PaletteItem> {
        (0..n)
            .map(|i| PaletteItem::new(format!("Item {i}")).hint(format!("⌘{i}")))
            .collect()
    }

    #[derive(Default)]
    struct AppState {
        queries: Vec<String>,
        selected: Vec<usize>,
        highlights: Vec<usize>,
        keys: usize,
        with_mods: Vec<(usize, Modifiers)>,
        /// What the sibling field of `sibling_root` received.
        sibling: Vec<String>,
    }

    fn build_widget(view: &CommandPaletteView<AppState>) -> CommandPaletteWidget {
        let mut counter = 0u64;
        View::<AppState>::build(view, &mut BuildCtx::new(&mut counter))
    }

    thread_local! {
        /// The text context every [`layout`] and [`layout_in`] of a test shares.
        ///
        /// Font registration is process-wide and a new context picks up what is
        /// registered when it is built, so a context per layout lets a sibling
        /// test that registers the bundled faces change the face, and the width,
        /// of the same text between two layouts of one test. A built context
        /// keeps its faces.
        static LAYOUT_TEXT: RefCell<TextContext> = RefCell::new(TextContext::new());
    }

    fn layout(w: &mut CommandPaletteWidget) {
        layout_in(w, Size::new(800.0, 600.0));
    }

    fn dispatch(
        w: &mut CommandPaletteWidget,
        state: &mut AppState,
        event: &InputEvent,
    ) -> EventResult {
        let s: &mut dyn Any = state;
        let mut ctx = EventCtx::new(s, Point::ZERO, Size::new(800.0, 600.0));
        w.event(&mut ctx, event)
    }

    // -- Focus lands in the input on open (first event) -----------------

    #[test]
    fn first_event_claims_focus_for_the_input() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(3),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        );
        let mut w = build_widget(&view);
        layout(&mut w);
        assert!(!w.input.is_focused(), "not yet focused before any event");

        let mut state = AppState::default();
        // Any first event triggers the autofocus routing.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, 5.0, 5.0));
        assert!(w.autofocused);
        assert!(
            w.input.is_focused(),
            "the input claims focus on the first event"
        );
    }

    #[test]
    fn scrim_down_as_the_first_event_never_claims_focus_and_still_dismisses() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(3),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        );
        let mut w = build_widget(&view);
        layout(&mut w);
        w.phase = Phase::Shown;
        assert!(!w.input.is_focused());

        let mut state = AppState::default();
        // A scrim tap (well outside the panel) delivered as the palette's very
        // first event: Down must not autofocus (no keyboard flash), and the
        // matching Up still begins the exit (the dismiss itself still works).
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 2.0, 2.0));
        assert!(w.autofocused, "the first-event gate still trips once");
        assert!(
            !w.input.is_focused(),
            "a scrim Down never claims focus, even as the first event"
        );
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 2.0, 2.0));
        assert!(
            !w.input.is_focused(),
            "no focus claim occurs anywhere in the scrim Down+Up sequence"
        );
        assert_eq!(w.phase, Phase::Exit, "the scrim tap still begins the exit");
    }

    #[test]
    fn typing_streams_on_query_after_focus() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(2),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        );
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();

        // First event auto-focuses; a Key then flows into the field via on_query.
        dispatch(&mut w, &mut state, &char_key("a"));
        assert!(w.input.is_focused());
        assert_eq!(
            state.queries,
            vec!["a".to_string()],
            "on_query streams the typed char"
        );
    }

    // -- on_select fires on row up-inside -------------------------------

    #[test]
    fn row_up_inside_fires_on_select() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(3),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        );
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();

        // Press+release inside row 1.
        let r = w.row_rects[1];
        let (cx, cy) = (r.center().x, r.center().y);
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, cx, cy));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, cx, cy));
        assert_eq!(state.selected, vec![1], "up-inside a row selects it");
    }

    #[test]
    fn release_outside_the_pressed_row_does_not_select() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(3),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        );
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();

        let r1 = w.row_rects[1];
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Down, r1.center().x, r1.center().y),
        );
        // Release over a different row.
        let r2 = w.row_rects[2];
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Up, r2.center().x, r2.center().y),
        );
        assert!(
            state.selected.is_empty(),
            "a release off the pressed row cancels"
        );
    }

    // -- Enter/exit staging: exit faster than enter ---------------------

    #[test]
    fn exit_is_faster_than_enter() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(1),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        );
        let mut w = build_widget(&view);
        let (enter, exit) = resolve_timings(None);

        // Enter: 150ms. Seed then settle.
        w.advance(ft_ms(0.0), enter, exit);
        let (_, _, animating_enter_mid) = w.advance(ft_ms(120.0), enter, exit);
        assert!(
            animating_enter_mid,
            "still entering at 120ms (< 150ms enter)"
        );
        w.advance(ft_ms(200.0), enter, exit);
        assert_eq!(w.phase, Phase::Shown);

        // Exit: 100ms — done before the 150ms an enter would take.
        w.begin_exit();
        w.advance(ft_ms(200.0), enter, exit); // seed exit clock
        let (_, _, animating_exit_mid) = w.advance(ft_ms(200.0 + 99.0), enter, exit);
        assert!(animating_exit_mid);
        let (_, _, animating_exit_end) = w.advance(ft_ms(200.0 + 150.0), enter, exit);
        assert!(!animating_exit_end, "the 100ms exit is done by 150ms");
        assert_eq!(w.phase, Phase::Dismissed);
    }

    #[test]
    fn scrim_cancel_begins_exit_and_fires_on_close() {
        let closed = Rc::new(Cell::new(0u32));
        let c = closed.clone();
        let view: CommandPaletteView<AppState> = command_palette(
            items(1),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        )
        .on_close(move || c.set(c.get() + 1));
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();
        w.phase = Phase::Shown;

        // Press+release outside the panel.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 2.0, 2.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 2.0, 2.0));
        assert_eq!(w.phase, Phase::Exit);
        let (enter, exit) = resolve_timings(None);
        w.advance(ft_ms(0.0), enter, exit);
        assert_eq!(closed.get(), 0, "on_close waits for the exit to finish");
        w.advance(ft_ms(300.0), enter, exit);
        assert_eq!(closed.get(), 1);
    }

    // -- dismissable(false): scrim + Escape are no-ops, close still works ---

    #[test]
    fn dismissable_false_blocks_scrim_tap() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(1),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        )
        .dismissable(false);
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();
        w.phase = Phase::Shown;

        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, 2.0, 2.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, 2.0, 2.0));
        assert_eq!(
            w.phase,
            Phase::Shown,
            "a scrim tap is a no-op when not dismissable"
        );
    }

    #[test]
    fn dismissable_false_blocks_escape() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(1),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        )
        .dismissable(false);
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();
        w.phase = Phase::Shown;

        let escape = InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        });
        let result = dispatch(&mut w, &mut state, &escape);
        assert_eq!(
            w.phase,
            Phase::Shown,
            "Escape is a no-op when not dismissable"
        );
        assert_eq!(result, EventResult::Handled, "Escape is still consumed");
    }

    #[test]
    fn dismissable_false_still_allows_on_select_close() {
        let view: CommandPaletteView<AppState> = command_palette(
            items(3),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        )
        .dismissable(false);
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();

        let r = w.row_rects[0];
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Down, r.center().x, r.center().y),
        );
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Up, r.center().x, r.center().y),
        );
        assert_eq!(
            state.selected,
            vec![0],
            "the explicit row-select close path always works"
        );
    }

    // -- Back-press parity: dismiss-signal observation -----------------

    #[test]
    fn dismiss_signal_bump_begins_exit_on_next_paint() {
        let signal = Rc::new(Cell::new(0u64));
        let view: CommandPaletteView<AppState> = command_palette(
            items(1),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        )
        .dismiss_signal(signal.clone());
        let mut w = build_widget(&view);
        layout(&mut w);
        w.phase = Phase::Shown;

        let mut rec = Recorder::default();
        let area = Size::new(800.0, 600.0);
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        w.paint(&mut pctx, &mut rec);
        assert_eq!(w.phase, Phase::Shown, "no bump yet — nothing happens");

        // A routed back press bumps the shared generation cell.
        signal.set(signal.get() + 1);
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        w.paint(&mut pctx, &mut rec);
        assert_eq!(
            w.phase,
            Phase::Exit,
            "the widget observes the bump on its next paint and begins exit"
        );

        // A second paint with no further bump must not re-trigger.
        w.phase = Phase::Shown;
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        w.paint(&mut pctx, &mut rec);
        assert_eq!(
            w.phase,
            Phase::Shown,
            "an already-observed generation never re-triggers"
        );
    }

    // -- Recording-scene token assertions (dark + light) ----------------

    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        rrects: Vec<(Point, Size, f64, Color)>,
        strokes: Vec<Color>,
        /// The solid brush of each glyph run, in paint order.
        glyph_colors: Vec<Color>,
        transforms: usize,
        transform_pops: u32,
    }
    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, r: f64, c: Color) {
            self.rrects.push((o, s, r, c));
        }
        fn draw_shadow(&mut self, _o: Point, _s: Size, _r: f64, _b: f64, _c: Color) {}
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.strokes.push(*c);
            }
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = &run.brush {
                self.glyph_colors.push(*c);
            }
        }
        fn push_transform(&mut self, _t: Affine) {
            self.transforms += 1;
        }
        fn pop_transform(&mut self) {
            self.transform_pops += 1;
        }
    }

    fn paint_shown(theme: &Theme) -> Recorder {
        let view: CommandPaletteView<AppState> = command_palette(
            items(2),
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        );
        let mut w = build_widget(&view);
        let mut tcx = TextContext::new();
        let area = Size::new(800.0, 600.0);
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(theme as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        w.phase = Phase::Shown;
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area).with_theme(theme);
        w.paint(&mut pctx, &mut rec);
        rec
    }

    #[test]
    fn panel_ring_and_scrim_resolve_dark_and_light() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(frust::Brightness::Light);
        for theme in [&dark, &light] {
            let rec = paint_shown(theme);
            // Scrim: the first full-area fill, at full opacity when Shown.
            assert_eq!(rec.rects[0].1, Size::new(800.0, 600.0));
            assert_eq!(
                rec.rects[0].2,
                with_alpha(theme.scheme().scrim, SCRIM_ALPHA)
            );
            // Panel surface fill.
            assert_eq!(rec.rrects[0].3, theme.scheme().surface_container_highest);
            assert_eq!(rec.rrects[0].2, theme.shape.large);
            // Amber ring stroke.
            assert_eq!(
                rec.strokes[0],
                with_alpha(theme.scheme().primary, RING_ALPHA)
            );
            assert_eq!(rec.transforms, 1);
            assert_eq!(rec.transform_pops, 1);
        }
        // Dark and light panels differ.
        assert_ne!(
            crate::baseline().scheme().surface_container_highest,
            crate::baseline()
                .with_brightness(frust::Brightness::Light)
                .scheme()
                .surface_container_highest
        );
    }

    // -- Navigator integration: scrim cancel pops with an empty result --

    #[derive(Default)]
    struct NavState {
        results: Vec<Option<usize>>,
    }

    fn app_page(
        controller: &NavigatorController<NavState>,
    ) -> impl FnMut(&mut NavState) -> NavigatorView<NavState> {
        let ctrl = controller.clone();
        move |_: &mut NavState| navigator(&ctrl, || core_any::<NavState, _>(sized(800.0, 600.0)))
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
    fn show_command_palette_dismisses_and_clears_focus_via_navigator() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(800.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_command_palette(
            &controller,
            || command_palette(items(3), |_s: &mut NavState, _q| {}, |_s, _i| {}),
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<usize>()),
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(300.0));

        // A tap on the input row is the palette's first event: it auto-focuses
        // the field and the shell tracks focus through the whole modal chain.
        root.event(&mut state, &ev(PointerPhase::Down, 300.0, 90.0));
        root.event(&mut state, &ev(PointerPhase::Up, 300.0, 90.0));
        assert!(
            root.is_focus_active(),
            "the input claimed focus through the modal chain"
        );

        // Scrim cancel: press+release near the bottom, well outside the top panel.
        root.event(&mut state, &ev(PointerPhase::Down, 5.0, 590.0));
        root.event(&mut state, &ev(PointerPhase::Up, 5.0, 590.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));
        root.paint(&mut Recorder::default(), ft_ms(700.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 5.0));

        assert_eq!(
            state.results,
            vec![None],
            "scrim cancel pops with an empty result"
        );
        // The palette page is gone; its focus/IME went with it (suppressing
        // container). No capture dangles into the revealed page.
        assert!(
            !root.is_pointer_captured(),
            "no capture survives the dismiss"
        );
    }

    #[test]
    fn back_request_animates_exit_then_pops_when_dismissable() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(800.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_command_palette(
            &controller,
            || command_palette(items(3), |_s: &mut NavState, _q| {}, |_s, _i| {}),
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<usize>()),
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(300.0));
        assert_eq!(controller.depth(), 2);

        // Route a back press (the `BackPolicy` entry point) instead of a scrim tap.
        controller.request_back();
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        assert_eq!(
            controller.depth(),
            2,
            "DismissAnimated leaves the stack unchanged immediately"
        );

        // The widget observes the dismiss-signal bump on its next paint and
        // stages an animated exit, popping itself once it completes.
        root.paint(&mut Recorder::default(), ft_ms(400.0));
        root.paint(&mut Recorder::default(), ft_ms(700.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 5.0));

        assert_eq!(
            state.results,
            vec![None],
            "back-dismiss pops with an empty result"
        );
        assert_eq!(controller.depth(), 1, "the palette page is gone");
    }

    #[test]
    fn back_request_is_vetoed_when_not_dismissable() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(800.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_command_palette(
            &controller,
            || {
                command_palette(items(3), |_s: &mut NavState, _q| {}, |_s, _i| {})
                    .dismissable(false)
            },
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<usize>()),
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(300.0));
        assert_eq!(controller.depth(), 2);

        controller.request_back();
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        assert_eq!(
            controller.depth(),
            2,
            "Veto leaves the stack unchanged — the back press is consumed but nothing happens"
        );
        assert!(
            state.results.is_empty(),
            "no pop, so no result callback fires"
        );
    }

    // -- Focus on appear: a palette pushed from code over a focused field --

    #[derive(Default)]
    struct OpenState {
        /// Edits the field on the page under the palette received.
        below: Vec<String>,
        queries: Vec<String>,
        selected: Vec<usize>,
        highlights: Vec<usize>,
        results: Vec<Option<usize>>,
    }

    /// A navigator whose root page is one text field bound to `below`, with
    /// the palette pushed from code (never through a pointer event) and the
    /// frames driven by hand: rebuild, layout and paint, no input between.
    struct OpenFixture {
        controller: NavigatorController<OpenState>,
        root: RenderRoot<OpenState, NavigatorView<OpenState>>,
        state: OpenState,
        tcx: TextContext,
        below: frust::FocusHandle,
        clock_ms: f64,
    }

    impl OpenFixture {
        /// The field below already holds the focus session.
        fn with_the_field_below_focused() -> Self {
            let mut f = OpenFixture {
                controller: NavigatorController::new(),
                root: RenderRoot::new(),
                state: OpenState::default(),
                tcx: TextContext::new(),
                below: frust::FocusHandle::new(),
                clock_ms: 0.0,
            };
            f.settle();
            f.below.request();
            f.settle();
            assert!(f.below.is_focused(), "fixture: the field below has focus");
            assert!(f.root.is_focus_active());
            f
        }

        fn frame(&mut self) {
            let ctrl = self.controller.clone();
            let below = self.below.clone();
            let mut app = move |_: &mut OpenState| {
                let below = below.clone();
                navigator(&ctrl, move || {
                    core_any::<OpenState, _>(
                        text_input(String::new(), |s: &mut OpenState, t: String| {
                            s.below.push(t)
                        })
                        .focus_handle(below.clone()),
                    )
                })
            };
            self.root.rebuild(&mut app, &mut self.state);
            self.root
                .layout_with_text(Size::new(800.0, 600.0), &mut self.tcx as &mut dyn Any);
            self.clock_ms += 100.0;
            self.root
                .paint(&mut Recorder::default(), ft_ms(self.clock_ms));
        }

        /// A second of frames: past the enter and exit ramps, and past the
        /// rebuild a focus grant is owed to.
        fn settle(&mut self) {
            for _ in 0..10 {
                self.frame();
            }
        }

        fn show(&mut self) {
            show_command_palette(
                &self.controller,
                || {
                    command_palette(
                        items(3),
                        |s: &mut OpenState, q| s.queries.push(q),
                        |s: &mut OpenState, i: usize| s.selected.push(i),
                    )
                    .on_highlight(|s: &mut OpenState, i: usize| s.highlights.push(i))
                },
                |s: &mut OpenState, result: PopResult| s.results.push(result.take::<usize>()),
            );
            self.settle();
        }

        fn send(&mut self, event: &InputEvent) {
            self.root.event(&mut self.state, event);
        }
    }

    #[test]
    fn a_palette_pushed_over_a_focused_field_takes_the_keyboard_without_a_press() {
        let mut f = OpenFixture::with_the_field_below_focused();
        f.show();
        assert_eq!(f.controller.depth(), 2, "the palette page is up");
        assert!(
            !f.below.is_focused(),
            "the field below gave the session up to the palette's field"
        );
        assert!(f.root.is_focus_active(), "the palette's field holds it");

        f.send(&char_key("x"));
        assert_eq!(
            f.state.queries,
            vec!["x".to_string()],
            "the next typed character lands in the palette query"
        );
        assert!(f.state.below.is_empty(), "the field below took no key");

        f.send(&key(NamedKey::ArrowDown));
        assert_eq!(f.state.highlights, vec![1], "ArrowDown moves the highlight");

        f.send(&key(NamedKey::Enter));
        assert_eq!(f.state.selected, vec![1], "Enter selects the highlight");
    }

    #[test]
    fn escape_closes_a_palette_pushed_over_a_focused_field() {
        let mut f = OpenFixture::with_the_field_below_focused();
        f.show();
        f.send(&key(NamedKey::Escape));
        f.settle();
        assert_eq!(f.controller.depth(), 1, "Escape closed the palette");
        assert_eq!(f.state.results, vec![None], "a cancel pops with no result");
        assert!(f.state.below.is_empty(), "the field below took no key");
    }

    #[test]
    fn an_ime_preedit_in_the_palette_field_keeps_its_keys() {
        let mut f = OpenFixture::with_the_field_below_focused();
        f.show();
        f.send(&InputEvent::Ime(frust_core::ImeEvent::Compose {
            text: "k".to_string(),
            cursor: Some((1, 1)),
        }));
        assert_eq!(
            f.state.queries.last().map(String::as_str),
            Some("k"),
            "the preedit reaches the palette's field"
        );
        // Enter belongs to the input method while its preedit is live: it
        // confirms the candidate and never reaches the palette's `on_key` hook.
        f.send(&key(NamedKey::Enter));
        assert!(
            f.state.selected.is_empty(),
            "Enter in a live preedit selects no row"
        );
        f.send(&InputEvent::Ime(frust_core::ImeEvent::Commit(
            "k".to_string(),
        )));
        f.send(&key(NamedKey::Enter));
        assert_eq!(
            f.state.selected,
            vec![0],
            "once committed, Enter selects the highlight again"
        );
        assert!(f.state.below.is_empty(), "the field below took nothing");
    }

    // -- Query ink: resolved from the theme, the constant only unthemed ----

    /// The glyph-run colours of a settled frame of a palette with one typed
    /// query and no rows (so the only runs are the prompt and the query).
    fn query_run_colors(theme: Option<Theme>) -> Vec<Color> {
        fn logic(_s: &mut AppState) -> CommandPaletteView<AppState> {
            command_palette(
                Vec::new(),
                |s: &mut AppState, q| s.queries.push(q),
                |s: &mut AppState, i: usize| s.selected.push(i),
            )
            .query("deploy")
        }
        let mut root: RenderRoot<AppState, CommandPaletteView<AppState>> = RenderRoot::new();
        if let Some(theme) = theme {
            root.set_theme(Box::new(theme));
        }
        let mut state = AppState::default();
        let mut tcx = TextContext::new();
        let mut rec = Recorder::default();
        for ms in [0.0, 100.0, 200.0, 300.0] {
            root.rebuild(&mut logic, &mut state);
            root.layout_with_text(Size::new(800.0, 600.0), &mut tcx as &mut dyn Any);
            rec = Recorder::default();
            root.paint(&mut rec, ft_ms(ms));
        }
        rec.glyph_colors
    }

    #[test]
    fn the_query_paints_in_the_theme_ink_under_a_light_theme() {
        // A non-baseline light theme, and Glyph's own light scheme.
        for light in [
            Theme::neutral().with_brightness(frust::Brightness::Light),
            crate::baseline().with_brightness(frust::Brightness::Light),
        ] {
            let ink = light.scheme().on_surface;
            assert_ne!(ink, LABEL_INK, "fixture: the light ink is not the fallback");
            let colors = query_run_colors(Some(light));
            assert!(
                colors.contains(&ink),
                "the typed query is painted with the theme's ink: {colors:?}"
            );
            assert!(
                !colors.contains(&LABEL_INK),
                "the unthemed fallback is not painted under a theme: {colors:?}"
            );
        }
    }

    #[test]
    fn the_query_keeps_the_fallback_ink_unthemed() {
        let colors = query_run_colors(None);
        assert!(
            colors.contains(&LABEL_INK),
            "with no theme the query paints the fallback ink: {colors:?}"
        );
    }

    #[test]
    fn semantics_is_a_modal_dialog() {
        fn logic(_s: &mut AppState) -> CommandPaletteView<AppState> {
            command_palette(
                items(1),
                |s: &mut AppState, q| s.queries.push(q),
                |s: &mut AppState, i: usize| s.selected.push(i),
            )
        }
        let mut root: RenderRoot<AppState, CommandPaletteView<AppState>> = RenderRoot::new();
        let mut state = AppState::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(800.0, 600.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Dialog)
            .expect("a Role::Dialog node is contributed");
        assert!(node.is_modal());
        assert_eq!(node.label(), Some("Command palette"));
    }

    #[test]
    fn the_query_placeholder_stays_painted_once_the_palette_has_focus() {
        fn logic(_s: &mut AppState) -> CommandPaletteView<AppState> {
            command_palette(
                items(1),
                |s: &mut AppState, q| s.queries.push(q),
                |s: &mut AppState, i: usize| s.selected.push(i),
            )
            .placeholder("Search")
        }
        let theme = crate::baseline();
        let placeholder_ink = theme.scheme().on_surface_variant;
        let mut root: RenderRoot<AppState, CommandPaletteView<AppState>> = RenderRoot::new();
        root.set_theme(Box::new(theme));
        let mut state = AppState::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(800.0, 600.0), &mut tcx as &mut dyn Any);
        let painted = |root: &mut RenderRoot<AppState, CommandPaletteView<AppState>>, ms| {
            let mut rec = Recorder::default();
            root.paint(&mut rec, ft_ms(ms));
            rec.glyph_colors
                .iter()
                .filter(|c| **c == placeholder_ink)
                .count()
        };
        let before = painted(&mut root, 600.0);
        assert!(before >= 1, "the empty query paints its placeholder");

        // A tap on the input row is the first event: it claims focus.
        root.event(&mut state, &ev(PointerPhase::Down, 300.0, 90.0));
        root.event(&mut state, &ev(PointerPhase::Up, 300.0, 90.0));
        assert!(root.is_focus_active(), "the input holds focus");
        assert_eq!(
            painted(&mut root, 1200.0),
            before,
            "the focused, empty query still paints its placeholder"
        );
    }

    // -- Typeface: the palette's own runs follow their type-scale roles ---

    #[cfg(feature = "bundled-fonts")]
    fn one_hinted_row(_: &mut ()) -> CommandPaletteView<()> {
        command_palette(
            vec![PaletteItem::new("deploy").hint("ctrl d")],
            |_s: &mut (), _q| {},
            |_s: &mut (), _i: usize| {},
        )
        .placeholder("Search")
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_paint_in_their_role_faces_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(one_hinted_row, crate::baseline(), Size::new(800.0, 600.0));
        // Prompt, query-field placeholder, row label, row hint.
        assert_eq!(
            faces,
            [
                Face::SpaceMono,
                Face::PlexMono,
                Face::PlexMono,
                Face::PlexMono
            ]
        );
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_follow_a_live_theme_family_swap_except_the_query_field() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(one_hinted_row, Size::new(800.0, 600.0));
        assert_eq!(
            before,
            [
                Face::SpaceMono,
                Face::PlexMono,
                Face::PlexMono,
                Face::PlexMono
            ]
        );
        // The query field takes the monospace family, which the role swap
        // leaves at IBM Plex Mono, so it does not flip with the roles.
        assert_eq!(
            after,
            [
                Face::PlexMono,
                Face::PlexMono,
                Face::SpaceMono,
                Face::SpaceMono
            ]
        );
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn query_field_follows_the_theme_monospace_family() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        use frust::MonospaceFamily;
        use frust::authoring::text::{FontFamily, GenericSlot};
        // Glyph's baseline with its monospace family swapped to Space Mono.
        // The query field's placeholder is the second run; the rest are unchanged.
        let theme = Theme::builder(crate::baseline())
            .extension(MonospaceFamily {
                family: FontFamily::stack_with_generic(["Space Mono"], GenericSlot::Monospace),
            })
            .build();
        let faces = painted_faces(one_hinted_row, theme, Size::new(800.0, 600.0));
        assert_eq!(
            faces,
            [
                Face::SpaceMono,
                Face::SpaceMono,
                Face::PlexMono,
                Face::PlexMono
            ],
            "the query field shapes in the theme's monospace family"
        );
    }

    // -- Rows, groups, keys, scrolling, slots ---------------------------

    /// `assert_eq!` for laid-out lengths, which carry float rounding.
    macro_rules! assert_close {
        ($a:expr, $b:expr $(,)?) => {
            assert_close!($a, $b, "{} != {}", $a, $b)
        };
        ($a:expr, $b:expr, $($msg:tt)+) => {
            assert!((($a) - ($b)).abs() < 1e-9, $($msg)+)
        };
    }

    fn key(k: NamedKey) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(k),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn palette(items: Vec<PaletteItem>) -> CommandPaletteView<AppState> {
        command_palette(
            items,
            |s: &mut AppState, q| s.queries.push(q),
            |s: &mut AppState, i: usize| s.selected.push(i),
        )
        .on_highlight(|s: &mut AppState, i: usize| s.highlights.push(i))
    }

    fn layout_in(w: &mut CommandPaletteWidget, area: Size) {
        LAYOUT_TEXT.with_borrow_mut(|tcx| {
            let mut lctx = LayoutCtx::with_text_context(tcx as &mut dyn Any);
            w.layout(&mut lctx, &BoxConstraints::tight(area));
        });
    }

    /// A fixed-size leaf view for the footer, empty and preview slots.
    struct Fixed(Size);
    struct FixedW(Size);
    impl<S: 'static> View<S> for Fixed {
        type Element = FixedW;
        fn build(&self, _c: &mut BuildCtx<'_>) -> FixedW {
            FixedW(self.0)
        }
        fn rebuild(&self, _p: &Self, e: &mut FixedW, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            e.0 = self.0;
            ChangeFlags::NONE
        }
    }
    impl Widget for FixedW {
        fn layout(&mut self, _c: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(self.0)
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    fn grouped_items() -> Vec<PaletteItem> {
        vec![
            PaletteItem::new("open file").group("Files"),
            PaletteItem::new("reload"),
            PaletteItem::new("run task").group("Commands"),
            PaletteItem::new("save file").group("Files"),
            PaletteItem::new("quit"),
        ]
    }

    #[test]
    fn groups_list_after_ungrouped_items_under_captions_in_first_seen_order() {
        let mut w = build_widget(&palette(grouped_items()));
        layout(&mut w);
        assert_eq!(
            w.lines,
            [
                LineKind::Item(1),
                LineKind::Item(4),
                LineKind::Caption(0),
                LineKind::Item(0),
                LineKind::Item(3),
                LineKind::Caption(1),
                LineKind::Item(2),
            ]
        );
        let names: Vec<&str> = w.captions.iter().map(|c| c.content.as_str()).collect();
        assert_eq!(names, ["Files", "Commands"]);
        // Laid out top to bottom in that order, captions at their own height.
        let ys = [
            w.row_rects[1].y0,
            w.row_rects[4].y0,
            w.caption_rects[0].y0,
            w.row_rects[0].y0,
            w.row_rects[3].y0,
            w.caption_rects[1].y0,
            w.row_rects[2].y0,
        ];
        assert!(ys.windows(2).all(|p| p[0] < p[1]), "{ys:?}");
        assert_close!(w.caption_rects[0].height(), CAPTION_H);
        assert_eq!(w.row_rects[0].y0, w.caption_rects[0].y1);
        assert_eq!(
            w.panel.height(),
            PANEL_PAD * 2.0 + INPUT_ROW_H + 5.0 * ROW_H + 2.0 * CAPTION_H
        );
        // The first enabled item in display order is highlighted, and an
        // ArrowDown walks display order, reporting indices into `items`.
        assert_eq!(w.highlight(), Some(1));
        let mut state = AppState::default();
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        assert_eq!(state.highlights, vec![4, 0]);
    }

    #[test]
    fn an_empty_group_name_is_no_group() {
        let (lines, captions) = plan_lines(&[PaletteItem::new("a").group("")]);
        assert_eq!(lines, [LineKind::Item(0)]);
        assert!(captions.is_empty());
    }

    fn accent_runs(items: Vec<PaletteItem>, theme: &Theme) -> usize {
        let mut w = build_widget(&palette(items));
        let mut tcx = TextContext::new();
        let area = Size::new(800.0, 600.0);
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(theme as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        w.phase = Phase::Shown;
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area).with_theme(theme);
        w.paint(&mut pctx, &mut rec);
        let accent = theme.scheme().primary;
        rec.glyph_colors.iter().filter(|c| **c == accent).count()
    }

    #[test]
    fn match_ranges_paint_in_the_accent_and_bad_ranges_are_ignored() {
        let theme = crate::baseline();
        // The prompt glyph is accent ink too: that is the baseline count.
        let plain = accent_runs(vec![PaletteItem::new("deploy")], &theme);
        let matched = accent_runs(
            vec![PaletteItem::new("deploy").matches(vec![0..2, 4..5])],
            &theme,
        );
        assert_eq!(matched, plain + 2, "two emphasised runs");
        #[allow(clippy::reversed_empty_ranges)]
        let bad = vec![50..60, 3..2, 4..4];
        let ignored = accent_runs(vec![PaletteItem::new("deploy").matches(bad)], &theme);
        assert_eq!(ignored, plain, "out-of-range and empty ranges draw nothing");
        // A range splitting a multi-byte char widens to its boundaries.
        let inside_e = std::iter::once(2..3).collect();
        let wide = accent_runs(vec![PaletteItem::new("héllo").matches(inside_e)], &theme);
        assert_eq!(wide, plain + 1);
        assert_eq!(sanitize_ranges("héllo", &[2..3, 0..1, 9..20]), vec![0..3]);
    }

    fn with_disabled(n: usize, disabled: &[usize]) -> Vec<PaletteItem> {
        (0..n)
            .map(|i| PaletteItem::new(format!("Item {i}")).enabled(!disabled.contains(&i)))
            .collect()
    }

    #[test]
    fn arrows_wrap_and_skip_disabled_home_end_and_page_down_jump() {
        let mut w = build_widget(&palette(with_disabled(12, &[0, 2, 11])).max_height(250.0));
        layout(&mut w);
        let mut state = AppState::default();
        assert_eq!(w.highlight(), Some(1), "the first enabled item");

        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        assert_eq!(w.highlight(), Some(3), "skips disabled 2");
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowUp));
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowUp));
        assert_eq!(w.highlight(), Some(10), "wraps past disabled 0 and 11");
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        assert_eq!(w.highlight(), Some(1), "wraps forward to the first enabled");

        dispatch(&mut w, &mut state, &key(NamedKey::End));
        assert_eq!(w.highlight(), Some(10));
        dispatch(&mut w, &mut state, &key(NamedKey::Home));
        assert_eq!(w.highlight(), Some(1));

        // A page is the rows that fit the viewport: 250 - 56 = 194 → 5 rows.
        assert_close!(w.viewport.height(), 194.0);
        dispatch(&mut w, &mut state, &key(NamedKey::PageDown));
        assert_eq!(w.highlight(), Some(6));
        dispatch(&mut w, &mut state, &key(NamedKey::PageDown));
        assert_eq!(w.highlight(), Some(10), "stops at the last enabled item");
        dispatch(&mut w, &mut state, &key(NamedKey::PageUp));
        assert_eq!(w.highlight(), Some(5));
        assert_eq!(state.highlights, vec![3, 1, 10, 1, 10, 1, 6, 10, 5]);
        assert!(state.queries.is_empty(), "no key reached the query field");
    }

    #[test]
    fn page_keys_cross_more_than_a_page_of_disabled_rows() {
        // Five rows a page; seven disabled rows between the two enabled ones.
        let disabled: Vec<usize> = (1..=7).collect();
        let mut w = build_widget(&palette(with_disabled(9, &disabled)).max_height(250.0));
        layout(&mut w);
        let mut state = AppState::default();
        assert_close!(w.viewport.height(), 194.0);
        assert_eq!(w.highlight(), Some(0));

        dispatch(&mut w, &mut state, &key(NamedKey::PageDown));
        assert_eq!(w.highlight(), Some(8), "past the target to the enabled row");
        dispatch(&mut w, &mut state, &key(NamedKey::PageDown));
        assert_eq!(w.highlight(), Some(8), "nothing enabled further down");
        dispatch(&mut w, &mut state, &key(NamedKey::PageUp));
        assert_eq!(w.highlight(), Some(0), "the mirror case");
        dispatch(&mut w, &mut state, &key(NamedKey::PageUp));
        assert_eq!(w.highlight(), Some(0), "nothing enabled further up");
        assert_eq!(state.highlights, vec![8, 0]);
    }

    #[test]
    fn enter_activates_the_highlighted_item() {
        let mut w = build_widget(&palette(items(4)));
        layout(&mut w);
        let mut state = AppState::default();
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        let result = dispatch(&mut w, &mut state, &key(NamedKey::Enter));
        assert_eq!(result, EventResult::Handled);
        assert_eq!(state.selected, vec![1]);
    }

    #[test]
    fn a_modified_arrow_stays_with_the_query_field() {
        let mut w = build_widget(&palette(items(4)));
        layout(&mut w);
        let mut state = AppState::default();
        let shifted = InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::ArrowDown),
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            repeat: false,
        });
        dispatch(&mut w, &mut state, &shifted);
        assert_eq!(w.highlight(), Some(0));
        assert!(state.highlights.is_empty());
    }

    #[test]
    fn a_long_list_scrolls_inside_a_panel_capped_at_max_height() {
        let mut w = build_widget(&palette(items(40)).max_height(300.0));
        layout(&mut w);
        let mut state = AppState::default();
        assert_eq!(w.panel.height(), 300.0, "the panel stops at max_height");
        assert_close!(w.viewport.height(), 300.0 - 2.0 * PANEL_PAD - INPUT_ROW_H);
        assert_eq!(w.overflow, 40.0 * ROW_H - w.viewport.height());

        let at = w.viewport.center();
        let wheel = |dy: f64| InputEvent::Scroll {
            position: at,
            delta: ScrollDelta::Pixels(0.0, dy),
        };
        dispatch(&mut w, &mut state, &wheel(100.0));
        assert_eq!(w.scroll_y, 100.0);
        dispatch(&mut w, &mut state, &wheel(1.0e6));
        assert_eq!(w.scroll_y, w.overflow, "clamped to the end");
        dispatch(&mut w, &mut state, &wheel(-1.0e6));
        assert_eq!(w.scroll_y, 0.0);

        // A drag past the slop pans and selects nothing.
        dispatch(&mut w, &mut state, &wheel(100.0));
        let (x, y) = (at.x, w.viewport.y0 + 10.0);
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, x, y + 60.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, x, y + 30.0));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Move, x, y));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, x, y));
        assert!(state.selected.is_empty(), "a pan is no tap");
        assert_eq!(w.scroll_y, 130.0, "panned by the post-slop travel");

        // A tap lands on the scrolled row under the pointer.
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, x, y));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, x, y));
        let expected = ((w.scroll_y + 10.0) / ROW_H).floor() as usize;
        assert_eq!(state.selected, vec![expected]);
        // The input row and the area below the panel are not the list.
        assert_eq!(w.row_at(Point::new(x, w.viewport.y1 + 1.0)), None);
    }

    #[test]
    fn the_highlighted_row_is_scrolled_into_view() {
        let mut w = build_widget(&palette(items(40)).max_height(300.0));
        layout(&mut w);
        let mut state = AppState::default();
        dispatch(&mut w, &mut state, &key(NamedKey::End));
        assert_eq!(w.highlight(), Some(39));
        assert_eq!(w.scroll_y, w.overflow);
        let visible = w.scrolled(w.row_rects[39]);
        assert!(visible.y0 >= w.viewport.y0 && visible.y1 <= w.viewport.y1);
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        assert_eq!(w.highlight(), Some(0), "wraps to the top");
        assert_eq!(w.scroll_y, 0.0);
    }

    #[test]
    fn a_caption_opening_a_group_is_revealed_with_its_first_row() {
        let mut items = items(12);
        items.extend((0..9).map(|i| PaletteItem::new(format!("grouped {i}")).group("More")));
        let mut w = build_widget(&palette(items).max_height(200.0));
        layout(&mut w);
        let mut state = AppState::default();
        dispatch(&mut w, &mut state, &key(NamedKey::End));
        assert_eq!(w.highlight(), Some(20));
        // Walk up until the group's first row: scrolling up to it shows its
        // caption too.
        for _ in 0..8 {
            dispatch(&mut w, &mut state, &key(NamedKey::ArrowUp));
        }
        assert_eq!(w.highlight(), Some(12));
        let caption = w.scrolled(w.caption_rects[0]);
        assert!((caption.y0 - w.viewport.y0).abs() < 1e-9, "{caption:?}");
    }

    #[test]
    fn a_controlled_highlight_reports_moves_and_follows_the_caller() {
        let view = palette(items(5)).highlighted(2);
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();
        assert_eq!(w.highlight(), Some(2));
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        assert_eq!(state.highlights, vec![3], "the move is reported");
        assert_eq!(w.highlight(), Some(2), "but not made by the palette");

        let next = palette(items(5)).highlighted(3);
        let mut counter = 0u64;
        let flags =
            View::<AppState>::rebuild(&next, &view, &mut w, &mut BuildCtx::new(&mut counter));
        assert_eq!(w.highlight(), Some(3));
        assert!(
            flags.contains(ChangeFlags::LAYOUT),
            "a key move reveals at layout"
        );
        dispatch(&mut w, &mut state, &key(NamedKey::Enter));
        assert_eq!(state.selected, vec![3]);
    }

    #[test]
    fn an_internal_highlight_moves_itself_and_resets_with_new_items() {
        let view = palette(items(5));
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        assert_eq!(w.highlight(), Some(2));
        let next = palette(with_disabled(3, &[0]));
        let mut counter = 0u64;
        View::<AppState>::rebuild(&next, &view, &mut w, &mut BuildCtx::new(&mut counter));
        assert_eq!(w.highlight(), Some(1), "back to the first enabled item");
    }

    #[test]
    fn hovering_a_row_highlights_it_once() {
        let mut w = build_widget(&palette(items(4)));
        layout(&mut w);
        let mut state = AppState::default();
        let r = w.row_rects[2];
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Move, r.center().x, r.center().y),
        );
        assert_eq!(w.highlight(), Some(2));
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Move, r.x0 + 4.0, r.y0 + 2.0),
        );
        assert_eq!(state.highlights, vec![2], "reported once per row entered");
        let r3 = w.row_rects[3];
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Move, r3.center().x, r3.center().y),
        );
        assert_eq!(state.highlights, vec![2, 3]);
    }

    #[test]
    fn a_hover_on_a_controlled_palette_does_not_scroll_on_rebuild() {
        let view = palette(items(40)).max_height(300.0).highlighted(0);
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();
        // The last, partly clipped visible row (244 px of viewport, 34 px rows).
        let r = w.scrolled(w.row_rects[7]);
        assert!(r.y1 > w.viewport.y1 && r.y0 < w.viewport.y1);
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Move, r.center().x, r.y0 + 2.0),
        );
        assert_eq!(state.highlights, vec![7]);
        let next = palette(items(40)).max_height(300.0).highlighted(7);
        let mut counter = 0u64;
        View::<AppState>::rebuild(&next, &view, &mut w, &mut BuildCtx::new(&mut counter));
        layout(&mut w);
        assert_eq!(w.scroll_y, 0.0, "the list stays put under the pointer");
    }

    #[test]
    fn a_rebuild_with_new_items_drops_a_held_press_and_the_hover() {
        let view = palette(items(4));
        let mut w = build_widget(&view);
        layout(&mut w);
        let mut state = AppState::default();
        let r = w.row_rects[1];
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Move, r.center().x, r.center().y),
        );
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Down, r.center().x, r.center().y),
        );
        assert_eq!(w.pressed_row, Some(1));

        let next = palette(items(3));
        let mut counter = 0u64;
        View::<AppState>::rebuild(&next, &view, &mut w, &mut BuildCtx::new(&mut counter));
        layout(&mut w);
        assert_eq!(w.pressed_row, None);
        assert_eq!(w.hover_row, None);
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Up, r.center().x, r.center().y),
        );
        assert!(state.selected.is_empty(), "the release selects nothing");
    }

    #[test]
    fn a_disabled_row_takes_no_press() {
        let mut w = build_widget(&palette(with_disabled(3, &[1])));
        layout(&mut w);
        let mut state = AppState::default();
        let r = w.row_rects[1];
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Down, r.center().x, r.center().y),
        );
        dispatch(
            &mut w,
            &mut state,
            &ev(PointerPhase::Up, r.center().x, r.center().y),
        );
        assert!(state.selected.is_empty());
    }

    #[test]
    fn a_footer_sits_under_the_list_and_the_empty_view_replaces_it() {
        let mut w = build_widget(&palette(items(3)).footer(Fixed(Size::new(100.0, 14.0))));
        layout(&mut w);
        assert_close!(w.footer_rect.height(), FOOTER_MIN_H);
        assert_eq!(w.footer_rect.y0, w.viewport.y1);
        assert_eq!(
            w.panel.height(),
            PANEL_PAD * 2.0 + INPUT_ROW_H + 3.0 * ROW_H + FOOTER_MIN_H
        );
        let footer = w.footer.as_ref().expect("a footer pod");
        assert!(footer.origin().y > w.viewport.y1);

        let empty = palette(Vec::new()).empty(Fixed(Size::new(200.0, 50.0)));
        let mut w = build_widget(&empty);
        layout(&mut w);
        assert_close!(w.viewport.height(), 50.0, "the body is the empty view");
        let pod = w.empty.as_ref().expect("an empty pod");
        assert_eq!(pod.origin().y, w.viewport.y0);
        let mut visited = 0;
        w.visit_children(&mut |_| visited += 1);
        assert_eq!(visited, 2, "the input and the empty view");

        // With items the empty view is neither laid out nor visited.
        let mut w = build_widget(&palette(items(1)).empty(Fixed(Size::new(200.0, 50.0))));
        layout(&mut w);
        let mut visited = 0;
        w.visit_children(&mut |_| visited += 1);
        assert_eq!(visited, 1);
    }

    #[test]
    fn the_preview_pane_shows_only_on_a_wide_enough_panel() {
        let area = Size::new(1200.0, 800.0);
        let wide = palette(items(3))
            .width(980.0)
            .max_height(660.0)
            .preview(Fixed(Size::new(380.0, 300.0)));
        let mut w = build_widget(&wide);
        layout_in(&mut w, area);
        assert!(w.preview_shown);
        assert_eq!(w.panel.width(), 980.0);
        assert_eq!(
            w.viewport.width(),
            980.0 - 2.0 * PANEL_PAD - DEFAULT_PREVIEW_WIDTH - PREVIEW_GAP
        );
        assert_eq!(w.preview_rect.x0, w.viewport.x1 + PREVIEW_GAP);
        assert_close!(
            w.viewport.height(),
            300.0,
            "the body fits the taller preview"
        );

        // One px under the threshold: hidden, and the list takes the width.
        let threshold =
            2.0 * PANEL_PAD + DEFAULT_PREVIEW_WIDTH + PREVIEW_GAP + PREVIEW_MIN_LIST_WIDTH;
        let narrow = palette(items(3))
            .width(threshold - 1.0)
            .preview(Fixed(Size::new(380.0, 300.0)));
        let mut w = build_widget(&narrow);
        layout_in(&mut w, area);
        assert!(!w.preview_shown);
        assert_eq!(w.viewport.width(), threshold - 1.0 - 2.0 * PANEL_PAD);
        assert_close!(w.viewport.height(), 3.0 * ROW_H);

        let at = palette(items(3))
            .width(threshold)
            .preview(Fixed(Size::new(380.0, 300.0)));
        let mut w = build_widget(&at);
        layout_in(&mut w, area);
        assert!(w.preview_shown, "shown at the threshold");
    }

    #[test]
    fn a_flat_palette_keeps_its_layout_while_its_rows_fit() {
        let mut w = build_widget(&palette(items(3)));
        layout(&mut w);
        // 800 x 600: a 560-wide panel centred, 14% down the spare height.
        let panel_h = 2.0 * PANEL_PAD + INPUT_ROW_H + 3.0 * ROW_H;
        assert_eq!(panel_h, 158.0);
        let y = (600.0 - 158.0) * TOP_FRACTION;
        let near = |a: Rect, b: Rect| {
            let d = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
            assert!(d.iter().all(|v| v.abs() < 1e-9), "{a:?} != {b:?}");
        };
        near(w.panel, Rect::new(120.0, y, 680.0, y + 158.0));
        near(w.input_rect, Rect::new(128.0, y + 8.0, 672.0, y + 48.0));
        assert_eq!(w.row_rects.len(), 3);
        for (i, row) in w.row_rects.iter().enumerate() {
            let top = y + 48.0 + i as f64 * 34.0;
            near(*row, Rect::new(128.0, top, 672.0, top + 34.0));
        }
        assert_eq!(w.overflow, 0.0);
        assert!(!w.preview_shown);
    }

    fn semantics_root(
        build: fn(&mut AppState) -> CommandPaletteView<AppState>,
    ) -> (RenderRoot<AppState, CommandPaletteView<AppState>>, AppState) {
        let mut root: RenderRoot<AppState, CommandPaletteView<AppState>> = RenderRoot::new();
        let mut state = AppState::default();
        let mut logic = build;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(800.0, 600.0), &mut tcx as &mut dyn Any);
        (root, state)
    }

    #[test]
    fn semantics_is_a_list_box_of_options_with_heading_captions() {
        fn logic(_s: &mut AppState) -> CommandPaletteView<AppState> {
            let mut items = grouped_items();
            items[4] = PaletteItem::new("quit")
                .detail("exit the app")
                .hint_keys(vec!["Ctrl".into(), "Q".into()])
                .enabled(false);
            palette(items)
        }
        let (mut root, mut state) = semantics_root(logic);
        let update = root.semantics();
        let of = |role: Role| -> Vec<(frust::accesskit::NodeId, frust::accesskit::Node)> {
            update
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == role)
                .map(|(id, n)| (*id, n.clone()))
                .collect()
        };
        assert_eq!(of(Role::ListBox).len(), 1);
        let headings: Vec<_> = of(Role::Heading)
            .into_iter()
            .map(|(_, n)| n.label().map(str::to_owned))
            .collect();
        assert_eq!(headings, [Some("Files".into()), Some("Commands".into())]);
        let options = of(Role::ListBoxOption);
        assert_eq!(options.len(), 5);
        let find = |label: &str| {
            options
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .cloned()
                .expect("an option")
        };
        let (_, reload) = find("reload");
        assert_eq!(reload.is_selected(), Some(true), "the highlighted option");
        assert_eq!(find("open file").1.is_selected(), Some(false));
        let (_, quit) = find("quit");
        assert!(quit.is_disabled());
        assert!(!quit.supports_action(Action::Click));
        assert_eq!(quit.description(), Some("exit the app, Ctrl Q"));

        // An option's bounds are its row (the hit target); Click selects it.
        let (save_id, save) = find("save file");
        assert!(save.supports_action(Action::Click));
        let b = save.bounds().expect("bounds");
        let mut w = build_widget(&logic(&mut AppState::default()));
        layout(&mut w);
        let r = w.row_rects[3];
        assert_eq!((b.x0, b.y0, b.x1, b.y1), (r.x0, r.y0, r.x1, r.y1));
        root.perform_accessibility_action(&mut state, save_id, Action::Click);
        assert_eq!(state.selected, vec![3], "the Click selects once");
    }

    #[test]
    fn a_scrolled_out_option_still_answers_an_accessibility_click() {
        fn logic(_s: &mut AppState) -> CommandPaletteView<AppState> {
            palette(items(40)).max_height(300.0)
        }
        let (mut root, mut state) = semantics_root(logic);
        let update = root.semantics();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::ListBoxOption && n.label() == Some("Item 30"))
            .map(|(id, n)| (*id, n.clone()))
            .expect("the option is published while scrolled out");
        assert!(node.supports_action(Action::Click));
        root.perform_accessibility_action(&mut state, id, Action::Click);
        assert_eq!(state.selected, vec![30]);
    }

    #[test]
    fn a_non_baseline_theme_colours_the_highlight_captions_and_matches() {
        let theme = Theme::neutral().with_brightness(frust::Brightness::Light);
        let items = vec![
            PaletteItem::new("alpha").matches(std::iter::once(0..1).collect()),
            PaletteItem::new("beta").group("Group"),
        ];
        let mut w = build_widget(&palette(items).footer(Fixed(Size::new(10.0, 10.0))));
        let mut tcx = TextContext::new();
        let area = Size::new(800.0, 600.0);
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(&theme as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        w.phase = Phase::Shown;
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area).with_theme(&theme);
        w.paint(&mut pctx, &mut rec);
        let s = theme.scheme();
        let fills: Vec<Color> = rec.rects.iter().map(|r| r.2).collect();
        assert!(fills.contains(&s.surface_container_high), "highlight wash");
        assert!(fills.contains(&s.outline_variant), "footer divider");
        assert_eq!(rec.rrects[0].3, s.surface_container_highest);
        assert!(
            rec.glyph_colors.contains(&s.on_surface_variant),
            "caption ink"
        );
        // Prompt plus the one emphasised range.
        assert_eq!(
            rec.glyph_colors.iter().filter(|c| **c == s.primary).count(),
            2
        );
        assert_ne!(
            s.surface_container_high,
            crate::baseline().scheme().surface_container_high
        );
    }

    #[test]
    fn leading_marks_detail_and_key_caps_paint_in_row_order() {
        let theme = crate::baseline();
        let items = vec![
            PaletteItem::new("open")
                .glyph("◆")
                .detail("a file")
                .hint("recent")
                .hint_keys(vec!["Ctrl".into(), "O".into()]),
            PaletteItem::new("plain"),
        ];
        let mut w = build_widget(&palette(items));
        let mut tcx = TextContext::new();
        let area = Size::new(800.0, 600.0);
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(&theme as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        assert!(w.has_marks);
        assert!(w.rows[0].keys_size.width > 0.0 && w.rows[0].detail_size.width > 0.0);
        assert_close!(
            w.row_rects[0].height(),
            ROW_H,
            "marks and caps keep the row height"
        );
        w.phase = Phase::Shown;
        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area).with_theme(&theme);
        w.paint(&mut pctx, &mut rec);
        // One outline per key cap, on top of the panel ring.
        assert_eq!(rec.strokes.len(), 3);
    }

    // -- on_key hook, Tab group jump, on_select_with ---------------------

    const ALT: Modifiers = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };

    fn key_mod(k: NamedKey, modifiers: Modifiers) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(k),
            modifiers,
            repeat: false,
        })
    }

    fn hooked(result: KeyEventResult) -> CommandPaletteView<AppState> {
        palette(items(3)).on_key(move |s: &mut AppState, _: &KeyEvent| {
            s.keys += 1;
            result
        })
    }

    #[test]
    fn the_key_hook_sees_keys_first_and_handled_stops_escape_and_arrows() {
        let mut w = build_widget(&hooked(KeyEventResult::Handled));
        layout(&mut w);
        let mut state = AppState::default();
        assert_eq!(
            dispatch(&mut w, &mut state, &key(NamedKey::Escape)),
            EventResult::Handled
        );
        assert_eq!(w.phase, Phase::Enter, "Escape was stopped by the hook");
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        dispatch(&mut w, &mut state, &key(NamedKey::Enter));
        assert_eq!(state.keys, 3, "the hook saw every key");
        assert!(state.highlights.is_empty(), "ArrowDown did not move");
        assert!(state.selected.is_empty(), "Enter did not select");
    }

    #[test]
    fn the_key_hook_answering_ignored_or_skip_leaves_the_palette_keys_working() {
        for result in [
            KeyEventResult::Ignored,
            KeyEventResult::SkipRemainingHandlers,
        ] {
            let mut w = build_widget(&hooked(result));
            layout(&mut w);
            let mut state = AppState::default();
            dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
            dispatch(&mut w, &mut state, &key(NamedKey::Enter));
            assert_eq!(state.highlights, vec![1]);
            assert_eq!(state.selected, vec![1]);
            dispatch(&mut w, &mut state, &key(NamedKey::Escape));
            assert_eq!(w.phase, Phase::Exit, "Escape still dismisses");
            assert_eq!(state.keys, 3);
        }
    }

    fn three_groups() -> Vec<PaletteItem> {
        vec![
            PaletteItem::new("a0").group("A"),
            PaletteItem::new("a1").group("A"),
            PaletteItem::new("b0").group("B").enabled(false),
            PaletteItem::new("c0").group("C"),
            PaletteItem::new("c1").group("C"),
            PaletteItem::new("d0").group("D"),
        ]
    }

    #[test]
    fn tab_and_shift_tab_move_between_groups_wrapping_and_skip_disabled_groups() {
        let mut w = build_widget(&palette(three_groups()));
        layout(&mut w);
        let mut state = AppState::default();
        let tab = key(NamedKey::Tab);
        let back = key_mod(NamedKey::Tab, Modifiers::SHIFT);
        assert_eq!(w.highlight(), Some(0));
        // B is fully disabled: A -> C -> D -> wrap to A.
        for want in [3, 5, 0] {
            assert_eq!(dispatch(&mut w, &mut state, &tab), EventResult::Handled);
            assert_eq!(w.highlight(), Some(want));
        }
        // Backwards: A -> D (wrap) -> C -> A.
        for want in [5, 3, 0] {
            assert_eq!(dispatch(&mut w, &mut state, &back), EventResult::Handled);
            assert_eq!(w.highlight(), Some(want));
        }
        assert_eq!(state.highlights, vec![3, 5, 0, 5, 3, 0]);
        // From the middle of a group it lands on the next group's first row.
        dispatch(&mut w, &mut state, &key(NamedKey::ArrowDown));
        assert_eq!(w.highlight(), Some(1));
        dispatch(&mut w, &mut state, &tab);
        assert_eq!(w.highlight(), Some(3));
    }

    #[test]
    fn leading_ungrouped_rows_count_as_a_group_for_tab() {
        let mut w = build_widget(&palette(grouped_items()));
        layout(&mut w);
        let mut state = AppState::default();
        // Ungrouped [1, 4], Files [0, 3], Commands [2].
        assert_eq!(w.highlight(), Some(1));
        for want in [0, 2, 1] {
            dispatch(&mut w, &mut state, &key(NamedKey::Tab));
            assert_eq!(w.highlight(), Some(want));
        }
    }

    #[test]
    fn the_palette_widget_answers_tab_handled_only_with_two_or_more_groups() {
        // The widget alone: one group is left unhandled, two groups with no
        // enabled row elsewhere are consumed without moving the highlight.
        for (items, handled) in [
            (vec![PaletteItem::new("a"), PaletteItem::new("b")], false),
            (
                vec![
                    PaletteItem::new("a").group("G"),
                    PaletteItem::new("b").group("G"),
                ],
                false,
            ),
            (
                vec![
                    PaletteItem::new("a").group("G"),
                    PaletteItem::new("b").group("H").enabled(false),
                ],
                true,
            ),
        ] {
            let mut w = build_widget(&palette(items));
            layout(&mut w);
            let mut state = AppState::default();
            for k in [key(NamedKey::Tab), key_mod(NamedKey::Tab, Modifiers::SHIFT)] {
                assert_eq!(
                    dispatch(&mut w, &mut state, &k) == EventResult::Handled,
                    handled
                );
            }
            assert!(state.highlights.is_empty());
        }
    }

    #[test]
    fn tab_with_two_groups_but_no_other_enabled_group_is_consumed_and_stays_put() {
        let (mut root, mut state) = focused_root(|_| {
            palette(vec![
                PaletteItem::new("a").group("G"),
                PaletteItem::new("b").group("H").enabled(false),
            ])
        });
        for k in [key(NamedKey::Tab), key_mod(NamedKey::Tab, Modifiers::SHIFT)] {
            assert!(root.event(&mut state, &k).handled, "Tab is consumed");
        }
        assert!(state.highlights.is_empty(), "the highlight did not move");
        assert!(root.is_focus_active(), "focus stayed on the query field");
    }

    #[test]
    fn tab_with_two_groups_jumps_through_the_focus_routed_path() {
        let (mut root, mut state) = focused_root(|_| palette(grouped_items()));
        assert!(root.event(&mut state, &key(NamedKey::Tab)).handled);
        assert!(
            root.event(&mut state, &key_mod(NamedKey::Tab, Modifiers::SHIFT))
                .handled
        );
        // Ungrouped [1, 4], Files [0, 3], Commands [2]: 1 -> 0 -> back to 1.
        assert_eq!(state.highlights, vec![0, 1]);
    }

    #[test]
    fn tab_with_fewer_than_two_groups_is_left_to_the_field_as_before() {
        for items in [
            vec![PaletteItem::new("a"), PaletteItem::new("b")],
            vec![
                PaletteItem::new("a").group("G"),
                PaletteItem::new("b").group("G"),
            ],
        ] {
            // The field's hook does not decline Tab: it is not skipped past
            // the field (the field itself leaves the key unhandled, as at the
            // base commit).
            let (mut root, mut state) = sibling_root(|| {
                palette(items.clone()).on_key(|s: &mut AppState, _: &KeyEvent| {
                    s.keys += 1;
                    KeyEventResult::Ignored
                })
            });
            // Unhandled by the palette, so it reaches the root's focus
            // traversal exactly as at the base commit: Tab leaves the palette
            // for the next focus stop, and the highlight stays.
            root.event(&mut state, &key(NamedKey::Tab));
            root.paint(&mut frust::authoring::DiscardScene, ft_ms(16.0));
            assert!(
                typed_into_sibling(&mut root, &mut state),
                "Tab moved focus to the sibling field"
            );
            root.event(&mut state, &key_mod(NamedKey::Tab, Modifiers::SHIFT));
            root.paint(&mut frust::authoring::DiscardScene, ft_ms(32.0));
            assert!(
                !typed_into_sibling(&mut root, &mut state),
                "Shift+Tab came back to the palette field"
            );
            assert!(state.highlights.is_empty());
            assert_eq!(state.keys, 2, "the app hook still saw both");
        }
    }

    #[test]
    fn the_key_hook_requests_a_redraw_whatever_it_answered() {
        fn handled(_: &mut AppState) -> CommandPaletteView<AppState> {
            hooked(KeyEventResult::Handled)
        }
        fn skipping(_: &mut AppState) -> CommandPaletteView<AppState> {
            hooked(KeyEventResult::SkipRemainingHandlers)
        }
        fn ignored(_: &mut AppState) -> CommandPaletteView<AppState> {
            hooked(KeyEventResult::Ignored)
        }
        for (result, logic) in [
            (
                KeyEventResult::Ignored,
                ignored as fn(&mut AppState) -> CommandPaletteView<AppState>,
            ),
            (KeyEventResult::SkipRemainingHandlers, skipping),
            (KeyEventResult::Handled, handled),
        ] {
            let (mut root, mut state) = focused_root(logic);
            // F2 is no palette key and the field takes nothing from it, so
            // only the hook can ask for the redraw.
            let outcome = root.event(&mut state, &key(NamedKey::F2));
            assert!(outcome.needs_redraw, "{result:?} still redraws");
            assert_eq!(state.keys, 1);
        }
    }

    #[test]
    fn the_key_hook_is_not_consulted_during_a_live_preedit() {
        let (mut root, mut state) = focused_root(|_| hooked(KeyEventResult::Ignored));
        root.event(&mut state, &key(NamedKey::F2));
        assert_eq!(state.keys, 1, "the hook runs with no preedit");
        root.event(
            &mut state,
            &InputEvent::Ime(frust_core::ImeEvent::Compose {
                text: "k".to_string(),
                cursor: Some((1, 1)),
            }),
        );
        root.event(&mut state, &key(NamedKey::F2));
        assert_eq!(state.keys, 1, "the hook stood down for the preedit");
        root.event(
            &mut state,
            &InputEvent::Ime(frust_core::ImeEvent::Commit("k".to_string())),
        );
        root.event(&mut state, &key(NamedKey::F2));
        assert_eq!(state.keys, 2, "the hook runs again once committed");
    }

    /// A root over the palette and a focusable field after it: the palette
    /// field holds focus, the sibling is the next Tab stop.
    fn sibling_root(
        view: impl Fn() -> CommandPaletteView<AppState>,
    ) -> (RenderRoot<AppState, frust::StackView<AppState>>, AppState) {
        let mut root: RenderRoot<AppState, frust::StackView<AppState>> = RenderRoot::new();
        let mut state = AppState::default();
        let mut logic = |_: &mut AppState| {
            frust::stack().child(view()).child(
                text_input(String::new(), |s: &mut AppState, t: String| {
                    s.sibling.push(t)
                })
                .label("sibling"),
            )
        };
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(800.0, 600.0), &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Down, 300.0, 90.0));
        root.event(&mut state, &ev(PointerPhase::Up, 300.0, 90.0));
        assert!(root.is_focus_active());
        // Tab stops register while painting.
        root.paint(&mut frust::authoring::DiscardScene, ft_ms(0.0));
        (root, state)
    }

    /// Type a letter and report where it landed: `true` when the sibling
    /// field took it, `false` when the palette's own field did.
    fn typed_into_sibling(
        root: &mut RenderRoot<AppState, frust::StackView<AppState>>,
        state: &mut AppState,
    ) -> bool {
        let (queries, sibling) = (state.queries.len(), state.sibling.len());
        root.event(state, &char_key("x"));
        assert_eq!(
            (state.queries.len() - queries) + (state.sibling.len() - sibling),
            1,
            "exactly one field took the letter"
        );
        state.sibling.len() > sibling
    }

    #[test]
    fn the_key_hook_runs_on_the_first_key_after_a_blur_ended_the_composition() {
        // A focusable footer inside the palette: Tab moves focus there, off
        // the field, and keys keep routing through the palette.
        fn with_footer(_: &mut AppState) -> CommandPaletteView<AppState> {
            hooked(KeyEventResult::Ignored).footer(frust::button("Footer", |_: &mut AppState| {}))
        }
        let (mut root, mut state) = focused_root(with_footer);
        root.paint(&mut frust::authoring::DiscardScene, ft_ms(0.0));
        root.event(
            &mut state,
            &InputEvent::Ime(frust_core::ImeEvent::Compose {
                text: "k".to_string(),
                cursor: Some((1, 1)),
            }),
        );
        root.event(&mut state, &key(NamedKey::F2));
        assert_eq!(state.keys, 0, "the hook stood down for the preedit");
        // Focus leaves the field without any event the field handles, and a
        // paint observes the loss; the composition has effectively ended.
        root.event(&mut state, &key(NamedKey::Tab));
        root.paint(&mut frust::authoring::DiscardScene, ft_ms(16.0));
        root.event(&mut state, &key(NamedKey::F2));
        assert_eq!(state.keys, 1, "the hook runs: no preedit is live");
    }

    fn select_with_view() -> CommandPaletteView<AppState> {
        palette(items(3)).on_select_with(|s: &mut AppState, i: usize, m: Modifiers| {
            s.with_mods.push((i, m));
        })
    }

    /// A root over `view` whose palette field already holds focus.
    fn focused_root(
        logic: fn(&mut AppState) -> CommandPaletteView<AppState>,
    ) -> (RenderRoot<AppState, CommandPaletteView<AppState>>, AppState) {
        let (mut root, mut state) = semantics_root(logic);
        // A tap on the input row focuses the field (as the placeholder test).
        root.event(&mut state, &ev(PointerPhase::Down, 300.0, 90.0));
        root.event(&mut state, &ev(PointerPhase::Up, 300.0, 90.0));
        assert!(root.is_focus_active());
        (root, state)
    }

    #[test]
    fn on_select_with_reports_the_held_modifiers_and_replaces_on_select() {
        let (mut root, mut state) = focused_root(|_| select_with_view());
        root.event(&mut state, &key(NamedKey::Enter));
        root.event(&mut state, &key_mod(NamedKey::Enter, ALT));
        assert_eq!(
            state.with_mods,
            vec![(0, Modifiers::NONE), (0, ALT)],
            "plain Enter passes no modifiers, Alt+Enter passes Alt"
        );
        assert!(state.queries.is_empty(), "the field inserted nothing");

        // A row tap with Alt held through the root's modifier state.
        let mut w = build_widget(&select_with_view());
        layout(&mut w);
        let c = w.row_rects[2].center();
        root.set_modifiers(ALT);
        root.event(&mut state, &ev(PointerPhase::Down, c.x, c.y));
        root.event(&mut state, &ev(PointerPhase::Up, c.x, c.y));
        assert_eq!(state.with_mods.last(), Some(&(2, ALT)));
        assert_eq!(state.with_mods.len(), 3);
        assert!(state.selected.is_empty(), "on_select is never called");
    }

    #[test]
    fn without_on_select_with_alt_enter_does_nothing_and_on_select_works() {
        let (mut root, mut state) = focused_root(|_| palette(items(3)));
        root.event(&mut state, &key_mod(NamedKey::Enter, ALT));
        assert!(state.selected.is_empty(), "Alt+Enter selects nothing");
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state.selected, vec![0]);
    }

    // -- Row height, top offset, section dividers, prompt and tones ------

    const TONES: [BadgeVariant; 6] = [
        BadgeVariant::Success,
        BadgeVariant::Warning,
        BadgeVariant::Error,
        BadgeVariant::Info,
        BadgeVariant::Neutral,
        BadgeVariant::Accent,
    ];

    /// Records glyph-run and filled-path inks and every rect fill.
    #[derive(Default)]
    struct InkRecorder {
        rects: Vec<(Point, Size, Color)>,
        runs: Vec<Color>,
        paths: Vec<(Point, Color)>,
    }
    impl PaintScene for InkRecorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = &run.brush {
                self.runs.push(*c);
            }
        }
        fn fill_path(&mut self, o: Point, _p: &BezPath, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.paths.push((o, *c));
            }
        }
    }

    /// Lay `w` out and paint it, settled, under `theme`.
    fn ink_paint(w: &mut CommandPaletteWidget, theme: Option<&Theme>) -> InkRecorder {
        let mut tcx = TextContext::new();
        let area = Size::new(800.0, 600.0);
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), theme.map(|t| t as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        w.phase = Phase::Shown;
        let mut rec = InkRecorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        if let Some(t) = theme {
            pctx = pctx.with_theme(t);
        }
        w.paint(&mut pctx, &mut rec);
        rec
    }

    /// The ink a real badge of `variant` paints its label in.
    fn badge_ink(theme: Option<&Theme>, variant: BadgeVariant) -> Color {
        let mut counter = 0u64;
        let view = crate::badge::badge("x", variant);
        let mut w = View::<()>::build(&view, &mut BuildCtx::new(&mut counter));
        let mut tcx = TextContext::new();
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), theme.map(|t| t as &dyn Any));
        let size = w.layout(&mut lctx, &BoxConstraints::loose(Size::new(200.0, 50.0)));
        let mut rec = InkRecorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, size);
        if let Some(t) = theme {
            pctx = pctx.with_theme(t);
        }
        w.paint(&mut pctx, &mut rec);
        rec.runs[0]
    }

    fn rebuild_flags(
        w: &mut CommandPaletteWidget,
        prev: &CommandPaletteView<AppState>,
        next: &CommandPaletteView<AppState>,
    ) -> ChangeFlags {
        let mut counter = 1000u64;
        View::<AppState>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    #[test]
    fn a_row_height_sizes_the_list_and_its_hit_targets() {
        let mut w = build_widget(&palette(items(3)).row_height(44.0));
        layout(&mut w);
        for r in &w.row_rects {
            assert_close!(r.height(), 44.0);
        }
        assert_close!(w.viewport.height(), 3.0 * 44.0);
        // A press just inside a row's lower edge selects that row.
        let mut state = AppState::default();
        let row = w.row_rects[1];
        let (x, y) = (row.center().x, row.y1 - 0.5);
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, x, y));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, x, y));
        assert_eq!(state.selected, vec![1]);
    }

    #[test]
    fn paging_and_scrolling_into_view_follow_the_row_height() {
        let mut w = build_widget(&palette(items(40)).row_height(60.0).max_height(300.0));
        layout(&mut w);
        assert_close!(w.overflow, 40.0 * 60.0 - w.viewport.height());
        let mut state = AppState::default();
        dispatch(&mut w, &mut state, &key(NamedKey::PageDown));
        let page = (w.viewport.height() / 60.0).floor() as usize;
        assert_eq!(w.highlight(), Some(page));
        let shown = w.scrolled(w.row_rects[page]);
        assert!(shown.y0 >= w.viewport.y0 && shown.y1 <= w.viewport.y1 + 1e-9);
    }

    #[test]
    fn a_row_height_under_the_text_is_raised_and_a_non_finite_one_is_the_default() {
        for small in [0.0, -5.0, 3.0] {
            let mut w = build_widget(&palette(items(2)).row_height(small));
            layout(&mut w);
            let text = w.rows[0].text_height();
            assert!(text >= w.rows[0].label_size.height && text > 10.0);
            assert_close!(w.row_rects[0].height(), text);
            assert_close!(w.row_rects[1].y0, w.row_rects[0].y1);
        }
        for bad in [f64::NAN, f64::INFINITY] {
            let mut w = build_widget(&palette(items(2)).row_height(bad));
            layout(&mut w);
            assert_close!(w.row_rects[0].height(), ROW_H);
        }
    }

    #[test]
    fn a_top_offset_places_the_panel_and_stays_inside_the_area() {
        let top = |offset: Option<f64>| {
            let mut w = build_widget(&palette(items(3)).top_offset(offset));
            layout(&mut w);
            (w.panel.y0, w.panel.y1, w.input_rect.y0)
        };
        let (y0, _, input) = top(Some(70.0));
        assert_eq!((y0, input), (70.0, 70.0 + PANEL_PAD));
        let (y0, y1, _) = top(Some(5000.0));
        assert_close!(y1, 600.0, "a too-large offset ends at the area's bottom");
        assert!(y0 > 0.0);
        assert_eq!(top(Some(-20.0)).0, 0.0);
        assert_eq!(top(Some(f64::NAN)), top(None));
        assert_close!(top(None).0, (600.0 - 158.0) * TOP_FRACTION);
        // A bare number works too.
        let mut w = build_widget(&palette(items(3)).top_offset(12.0));
        layout(&mut w);
        assert_eq!(w.panel.y0, 12.0);
    }

    #[test]
    fn section_dividers_sit_above_every_caption_but_the_first() {
        let theme = Theme::neutral();
        let hairlines = |w: &mut CommandPaletteWidget| -> Vec<(Point, Size)> {
            ink_paint(w, Some(&theme))
                .rects
                .into_iter()
                .filter(|r| r.1.height == DIVIDER_W)
                .map(|(o, s, c)| {
                    assert_eq!(c, theme.scheme().outline_variant);
                    (o, s)
                })
                .collect()
        };
        let mut items = grouped_items();
        items.push(PaletteItem::new("last").group("More"));
        let mut plain = build_widget(&palette(items.clone()));
        assert!(hairlines(&mut plain).is_empty(), "none by default");

        let mut w = build_widget(&palette(items).section_dividers(true));
        let lines = hairlines(&mut w);
        assert_eq!(w.caption_rects.len(), 3);
        let expected: Vec<(Point, Size)> = w.caption_rects[1..]
            .iter()
            .map(|r| (r.origin(), Size::new(r.width(), DIVIDER_W)))
            .collect();
        assert_eq!(lines, expected);
        assert_eq!(w.caption_rects, plain.caption_rects, "they take no room");
        assert_eq!(w.row_rects, plain.row_rects);
    }

    #[test]
    fn a_custom_prompt_is_laid_out_and_the_field_starts_after_it() {
        let field_x = |w: &CommandPaletteWidget| w.input.origin().x - w.input_rect.x0;
        let mut plain = build_widget(&palette(items(1)));
        layout(&mut plain);
        assert_eq!(plain.prompt.content, ">");

        let mut w = build_widget(&palette(items(1)).prompt("find:"));
        layout(&mut w);
        assert_eq!(w.prompt.content, "find:");
        assert!(w.prompt_size.width > plain.prompt_size.width);
        assert_close!(field_x(&w), ROW_PAD_X + w.prompt_size.width + PROMPT_GAP);

        let mut w = build_widget(&palette(items(1)).prompt(""));
        layout(&mut w);
        assert_close!(field_x(&w), ROW_PAD_X, "no prompt, no gap");
    }

    #[test]
    fn a_prompt_icon_replaces_the_prompt_text_in_the_accent_ink() {
        let theme = Theme::neutral();
        let icon = palette(Vec::new()).prompt_icon(frust::icons::REFRESH);
        let mut w = build_widget(&icon);
        let rec = ink_paint(&mut w, Some(&theme));
        let at = Point::new(
            w.input_rect.x0 + ROW_PAD_X,
            w.input_rect.y0 + (INPUT_ROW_H - MARK_W) / 2.0,
        );
        assert_eq!(rec.paths, vec![(at, theme.scheme().primary)]);
        assert!(!rec.runs.contains(&theme.scheme().primary), "no text");
        assert_close!(
            w.input.origin().x - w.input_rect.x0,
            ROW_PAD_X + MARK_W + PROMPT_GAP
        );
        // The prompt text set last wins.
        let mut w = build_widget(
            &palette(Vec::new())
                .prompt_icon(frust::icons::REFRESH)
                .prompt("$"),
        );
        assert!(ink_paint(&mut w, Some(&theme)).paths.is_empty());
    }

    #[test]
    fn a_tone_is_the_ink_a_badge_paints_for_that_variant() {
        let mut bare = Theme::neutral();
        bare.extensions = Default::default();
        assert!(bare.extension::<StatusPalette>().is_none());
        let light = Theme::neutral().with_brightness(frust::Brightness::Light);
        let glyph = crate::baseline();
        for theme in [None, Some(&glyph), Some(&light), Some(&bare)] {
            for tone in TONES {
                assert_eq!(
                    resolve_tone(theme, tone),
                    badge_ink(theme, tone),
                    "{tone:?}"
                );
            }
        }
    }

    #[test]
    fn toned_captions_and_marks_paint_their_tone_and_the_rest_stays_muted() {
        let light = Theme::neutral().with_brightness(frust::Brightness::Light);
        let glyph = crate::baseline();
        for theme in [None, Some(&glyph), Some(&light)] {
            let warning = badge_ink(theme, BadgeVariant::Warning);
            let error = badge_ink(theme, BadgeVariant::Error);
            let info = badge_ink(theme, BadgeVariant::Info);
            let muted = resolve_muted(theme);
            let mut w = build_widget(&palette(vec![
                PaletteItem::new("a")
                    .icon(frust::icons::REFRESH)
                    .mark_tone(BadgeVariant::Error),
                PaletteItem::new("b").icon(frust::icons::REFRESH),
                PaletteItem::new("c")
                    .glyph("*")
                    .mark_tone(BadgeVariant::Info)
                    .group("One"),
                // A later row may carry the tone; the first one set decides.
                PaletteItem::new("d")
                    .group("One")
                    .group_tone(BadgeVariant::Warning),
                PaletteItem::new("e")
                    .group("One")
                    .group_tone(BadgeVariant::Success),
                PaletteItem::new("f").group("Two"),
            ]));
            assert_eq!(w.caption_tones, [Some(BadgeVariant::Warning), None]);
            let rec = ink_paint(&mut w, theme);
            let icons: Vec<Color> = rec.paths.iter().map(|p| p.1).collect();
            assert_eq!(icons, [error, muted]);
            let label = resolve_label(theme);
            // From the rows on: the prompt and the field paint first.
            assert!(
                rec.runs.ends_with(&[
                    label, label, warning, info, label, label, label, muted, label
                ]),
                "{:?}",
                rec.runs
            );
        }
    }

    #[test]
    fn changing_an_option_flags_the_pass_it_needs() {
        let base = || palette(grouped_items());
        let both = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        let toned = |f: fn(PaletteItem) -> PaletteItem| {
            let mut items = grouped_items();
            items[0] = f(items[0].clone());
            palette(items)
        };
        for (next, expected) in [
            (base(), ChangeFlags::NONE),
            (base().row_height(44.0), both),
            (base().top_offset(70.0), both),
            (base().section_dividers(true), ChangeFlags::PAINT),
            (base().prompt("$"), both),
            (base().prompt_icon(frust::icons::REFRESH), both),
            (toned(|it| it.mark_tone(BadgeVariant::Info)), both),
            (toned(|it| it.group_tone(BadgeVariant::Info)), both),
        ] {
            let prev = base();
            let mut w = build_widget(&prev);
            layout(&mut w);
            // The rebuilt widget lays out as a fresh one does.
            assert_eq!(rebuild_flags(&mut w, &prev, &next), expected);
            layout(&mut w);
            let mut fresh = build_widget(&next);
            layout(&mut fresh);
            assert_eq!(w.panel, fresh.panel);
            assert_eq!(w.row_rects, fresh.row_rects);
            assert_eq!(w.input.origin(), fresh.input.origin());
            assert_eq!(w.caption_tones, fresh.caption_tones);
            assert_eq!(w.section_dividers, fresh.section_dividers);
        }
    }

    /// A leaf reporting the width a narrow string takes in [`PROBE_FAMILY`],
    /// else in the proportional system face.
    #[cfg(feature = "bundled-fonts")]
    struct FaceProbe(Rc<Cell<f64>>);
    #[cfg(feature = "bundled-fonts")]
    impl<S: 'static> View<S> for FaceProbe {
        type Element = FaceProbe;
        fn build(&self, _c: &mut BuildCtx<'_>) -> FaceProbe {
            FaceProbe(self.0.clone())
        }
        fn rebuild(&self, _p: &Self, e: &mut FaceProbe, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            e.0 = self.0.clone();
            ChangeFlags::LAYOUT
        }
    }
    #[cfg(feature = "bundled-fonts")]
    impl Widget for FaceProbe {
        fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            self.0.set(probe_width(ctx.text_context::<TextContext>()));
            bc.constrain(Size::new(10.0, 10.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    /// A family only
    /// [`a_registration_between_two_layouts_leaves_them_alike`] registers. As
    /// long as "Space Mono", whose name it replaces in a bundled face.
    #[cfg(feature = "bundled-fonts")]
    const PROBE_FAMILY: &str = "Probe Face";

    #[cfg(feature = "bundled-fonts")]
    fn probe_width(tcx: &mut TextContext) -> f64 {
        let family = FontFamily::stack_with_generic([PROBE_FAMILY], GenericSlot::SansSerif);
        let style = TextStyle::new(20.0, Color::BLACK).with_family(family);
        tcx.layout("iiiiiiii", &style, None).size().width
    }

    /// Registers a bundled Space Mono face process-wide as [`PROBE_FAMILY`].
    #[cfg(feature = "bundled-fonts")]
    fn register_probe_family() {
        let utf16 = |name: &str| -> Vec<u8> {
            let units = name.encode_utf16();
            units.flat_map(u16::to_be_bytes).collect()
        };
        let (from, to) = (utf16("Space Mono"), utf16(PROBE_FAMILY));
        assert_eq!(from.len(), to.len(), "the name table keeps its offsets");
        let named = |face: &&&[u8]| face.windows(from.len()).any(|w| w == from);
        let mut face = crate::font_data().iter().find(named).unwrap().to_vec();
        for at in 0..=face.len() - from.len() {
            if face[at..].starts_with(&from) {
                face[at..at + to.len()].copy_from_slice(&to);
            }
        }
        let families = TextContext::new().register_fonts(face).unwrap();
        assert_eq!(families[0].name, PROBE_FAMILY);
    }

    /// The layouts of one test share one text context, so a registration
    /// another test makes between them cannot change their faces.
    ///
    /// The registered family is this test's own: whatever the other tests
    /// registered before, it is unknown at the first layout, and a context
    /// built after the registration resolves it.
    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn a_registration_between_two_layouts_leaves_them_alike() {
        let lay_out = || {
            let width = Rc::new(Cell::new(0.0));
            let view = palette(grouped_items()).footer(FaceProbe(width.clone()));
            let mut w = build_widget(&view);
            layout(&mut w);
            (width.get(), w)
        };
        let (early_width, early) = lay_out();
        register_probe_family();
        let new_width = probe_width(&mut TextContext::new());
        assert_ne!(new_width, early_width, "a new context takes the new face");
        let (late_width, late) = lay_out();
        assert_eq!(late_width, early_width, "the shared one keeps its own");
        assert_eq!(late.prompt_size, early.prompt_size);
        assert_eq!(late.input.origin(), early.input.origin());
        assert_eq!(late.row_rects, early.row_rects);
    }

    // -- Long labels and details -----------------------------------------

    const LONG: &str = "a very long piece of row text that keeps going well past the width of any \
                        panel these tests lay out, and then some more";

    /// The one row of `item`'s palette laid out in a panel `width` wide.
    fn sized_row(item: PaletteItem, width: f64) -> CommandPaletteWidget {
        let mut w = build_widget(&palette(vec![item]).width(width));
        layout(&mut w);
        w
    }

    /// The width row 0 leaves its label, detail and the gap between them.
    fn text_room(w: &CommandPaletteWidget) -> f64 {
        let row = &w.rows[0];
        let mut room = w.row_rects[0].width() - 2.0 * ROW_PAD_X;
        if w.has_marks {
            room -= MARK_W + MARK_GAP;
        }
        for trailing in [row.hint_size.width, row.keys_size.width] {
            if trailing > 0.0 {
                room -= trailing + TRAIL_GAP;
            }
        }
        room
    }

    fn label_cut(w: &CommandPaletteWidget) -> bool {
        w.rows[0].label.layout.as_ref().unwrap().is_ellipsized()
    }

    fn detail_cut(w: &CommandPaletteWidget) -> bool {
        let detail = w.rows[0].detail.as_ref().unwrap();
        detail.layout.as_ref().unwrap().is_ellipsized()
    }

    /// The x of every painted glyph.
    #[derive(Default)]
    struct GlyphXs(Vec<f64>);
    impl PaintScene for GlyphXs {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            let x = run.transform.translation().x;
            self.0.extend(run.glyphs.iter().map(|g| x + f64::from(g.x)));
        }
    }

    fn row_glyph_xs(w: &CommandPaletteWidget) -> Vec<f64> {
        let ink = Color::BLACK;
        let inks = Inks {
            label: ink,
            muted: ink,
            hover: ink,
            divider: ink,
        };
        let mut rec = GlyphXs::default();
        paint_row(
            &w.rows[0],
            w.row_rects[0],
            w.has_marks,
            inks,
            None,
            &mut rec,
        );
        rec.0
    }

    #[test]
    fn a_long_label_ends_before_the_hint_and_key_caps() {
        let keys = || vec!["Ctrl".to_string(), "O".to_string()];
        for item in [
            PaletteItem::new(LONG),
            PaletteItem::new(LONG).hint("recent"),
            PaletteItem::new(LONG).hint_keys(keys()),
            PaletteItem::new(LONG)
                .glyph("*")
                .hint("recent")
                .hint_keys(keys()),
        ] {
            let natural = sized_row(item.clone(), 800.0).rows[0].hint_size;
            let w = sized_row(item, 400.0);
            let row = &w.rows[0];
            assert!(label_cut(&w));
            assert_eq!(row.hint_size, natural, "the hint is never cut");
            let room = text_room(&w);
            assert!(row.label_size.width <= room + 1e-3);
            assert!(row.label_size.width > room - 20.0, "and fills its room");
        }
    }

    #[test]
    fn a_long_detail_ends_before_the_hint_and_leaves_a_short_label_whole() {
        let w = sized_row(PaletteItem::new("open").detail(LONG).hint("recent"), 400.0);
        let row = &w.rows[0];
        assert!(!label_cut(&w) && detail_cut(&w));
        let used = row.label_size.width + DETAIL_GAP + row.detail_size.width;
        assert!(used <= text_room(&w) + 1e-3);
        assert!(used > text_room(&w) - 20.0, "the detail takes the rest");
    }

    #[test]
    fn a_long_label_and_detail_share_the_row_sixty_to_forty() {
        let w = sized_row(PaletteItem::new(LONG).detail(LONG).hint("recent"), 500.0);
        assert!(label_cut(&w) && detail_cut(&w));
        let room = text_room(&w) - DETAIL_GAP;
        for (size, share) in [(w.rows[0].label_size, 0.6), (w.rows[0].detail_size, 0.4)] {
            assert!(size.width <= room * share + 1e-3);
            assert!(size.width > room * share - 20.0);
        }
        // A short detail stays whole and its unused share goes to the label.
        let w = sized_row(PaletteItem::new(LONG).detail("x").hint("recent"), 500.0);
        assert!(label_cut(&w) && !detail_cut(&w));
        assert!(w.rows[0].label_size.width > (text_room(&w) - DETAIL_GAP) * 0.8);
    }

    #[test]
    fn widths_are_shared_only_when_the_row_overflows() {
        assert_eq!(share_width(100.0, 70.0, 30.0), (None, None));
        assert_eq!(share_width(100.0, 90.0, 20.0), (Some(80.0), None));
        assert_eq!(share_width(100.0, 50.0, 90.0), (None, Some(50.0)));
        assert_eq!(share_width(100.0, 90.0, 90.0), (Some(60.0), Some(40.0)));
        assert_eq!(share_width(-5.0, 9.0, 0.0), (Some(0.0), None));
    }

    #[test]
    fn matches_in_the_visible_part_of_a_cut_label_stay_highlighted() {
        let theme = crate::baseline();
        let len = LONG.len();
        let long = |matches| vec![PaletteItem::new(LONG).hint("recent").matches(matches)];
        let plain = accent_runs(long(Vec::new()), &theme);
        let cut = accent_runs(long(vec![0..1, 7..11, len - 4..len]), &theme);
        assert_eq!(cut, plain + 2, "the range past the cut paints nothing");
        // A range the cut falls inside keeps its visible part highlighted.
        let straddling = accent_runs(long(std::iter::once(2..len).collect()), &theme);
        assert!(straddling > plain);
    }

    #[test]
    fn a_panel_width_change_cuts_the_row_again() {
        let item = || vec![PaletteItem::new(LONG).detail(LONG).hint("recent")];
        let mut w = build_widget(&palette(item()));
        let sizes = |w: &CommandPaletteWidget| (w.rows[0].label_size, w.rows[0].detail_size);
        let mut seen = Vec::new();
        for area_w in [500.0, 320.0, 500.0] {
            layout_in(&mut w, Size::new(area_w, 600.0));
            let mut fresh = build_widget(&palette(item()));
            layout_in(&mut fresh, Size::new(area_w, 600.0));
            assert_eq!(sizes(&w), sizes(&fresh), "at {area_w}");
            seen.push(sizes(&w).0.width);
        }
        assert!(seen[1] < seen[0]);
        assert_close!(seen[0], seen[2]);
        // Wide enough again, a cut label comes back whole.
        let mut w = build_widget(&palette(vec![PaletteItem::new("a moderately long label")]));
        layout_in(&mut w, Size::new(120.0, 600.0));
        assert!(label_cut(&w));
        layout_in(&mut w, Size::new(500.0, 600.0));
        assert!(!label_cut(&w));
    }

    #[test]
    fn a_cut_right_to_left_label_starts_at_the_label_origin() {
        let rtl = "שלום עולם זהו טקסט ארוך מאוד שלא נכנס בשורה אחת של הלוח";
        let w = sized_row(PaletteItem::new(rtl).hint("recent"), 300.0);
        assert!(label_cut(&w));
        let first = row_glyph_xs(&w).into_iter().fold(f64::INFINITY, f64::min);
        let origin = w.row_rects[0].x0 + ROW_PAD_X;
        assert!((first - origin).abs() < 0.01, "{first} at {origin}");
    }

    // -- A label keeps a readable width ----------------------------------

    fn many_keys() -> Vec<String> {
        ["Ctrl", "Alt", "Shift", "Super", "Enter"]
            .map(String::from)
            .to_vec()
    }

    /// How many paths row 0 strokes: one border per painted key cap.
    fn caps_painted(w: &CommandPaletteWidget) -> usize {
        #[derive(Default)]
        struct Strokes(usize);
        impl PaintScene for Strokes {
            fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
            fn draw_text(&mut self, _o: Point, _t: &str) {}
            fn stroke_path(&mut self, _o: Point, _p: &BezPath, _w: f64, _b: &Brush) {
                self.0 += 1;
            }
        }
        let ink = Color::BLACK;
        let inks = Inks {
            label: ink,
            muted: ink,
            hover: ink,
            divider: ink,
        };
        let mut rec = Strokes::default();
        paint_row(
            &w.rows[0],
            w.row_rects[0],
            w.has_marks,
            inks,
            None,
            &mut rec,
        );
        rec.0
    }

    /// Row 0 paints a label from its origin, and nothing it paints overlaps.
    fn assert_label_reads(w: &CommandPaletteWidget) {
        let row = &w.rows[0];
        let width = row.label_size.width;
        assert!(width >= LABEL_MIN_W, "the label is only {width} wide");
        let mark = if w.has_marks { MARK_W + MARK_GAP } else { 0.0 };
        let origin = w.row_rects[0].x0 + ROW_PAD_X + mark;
        let xs = row_glyph_xs(w);
        assert!(xs.iter().any(|x| (x - origin).abs() < 0.01), "{xs:?}");
        assert!(width <= text_room(w) + 1e-3, "the label meets the trailing");
    }

    #[test]
    fn a_hint_wider_than_the_panel_is_cut_and_the_label_still_paints() {
        for width in [160.0, 240.0, 400.0] {
            for item in [
                PaletteItem::new(LONG).hint(LONG),
                PaletteItem::new(LONG).detail(LONG).hint(LONG),
                PaletteItem::new(LONG).hint(LONG).glyph("*"),
            ] {
                let w = sized_row(item, width);
                assert_label_reads(&w);
                let row = &w.rows[0];
                assert!(row.hint_size.width > 0.0, "the hint shows its start");
                assert!(
                    row.hint
                        .as_ref()
                        .unwrap()
                        .layout
                        .as_ref()
                        .unwrap()
                        .is_ellipsized()
                );
                assert_eq!(row.detail_size, Size::ZERO, "the detail yields first");
            }
        }
        // A hint that would exactly fill the row still leaves the label.
        let item = PaletteItem::new(LONG)
            .detail(LONG)
            .hint("a hint nearly as wide as the row");
        let hint_w = sized_row(item.clone(), 800.0).rows[0].hint_size.width;
        let width = hint_w + 2.0 * (PANEL_PAD + ROW_PAD_X) + TRAIL_GAP;
        assert_label_reads(&sized_row(item, width));
    }

    #[test]
    fn a_short_label_stays_whole_beside_a_hint_wider_than_the_panel() {
        let w = sized_row(PaletteItem::new("ab").hint(LONG), 240.0);
        let row = &w.rows[0];
        assert!(!label_cut(&w) && row.label_size.width > 0.0);
        let left = text_room(&w) - row.label_size.width;
        assert!((-1e-3..20.0).contains(&left), "the hint takes the rest");
    }

    #[test]
    fn the_hint_gives_way_before_the_key_caps_do() {
        let item = PaletteItem::new(LONG).hint(LONG).hint_keys(many_keys());
        let keys_w = sized_row(item.clone(), 800.0).rows[0].keys_size.width;
        let around = 2.0 * (PANEL_PAD + ROW_PAD_X) + TRAIL_GAP;
        // Room for the caps and the label only.
        let w = sized_row(item.clone(), around + keys_w + LABEL_RESERVE + 1.0);
        assert_label_reads(&w);
        assert_eq!(w.rows[0].hint_size, Size::ZERO);
        assert_close!(w.rows[0].keys_size.width, keys_w);
        assert_eq!(caps_painted(&w), many_keys().len());
        // Too narrow for the caps as well: only the label is left.
        let w = sized_row(item, around + keys_w + LABEL_RESERVE - 1.0);
        assert_label_reads(&w);
        assert_eq!(w.rows[0].hint_size, Size::ZERO);
        assert_eq!(w.rows[0].keys_size, Size::ZERO);
        assert_eq!(caps_painted(&w), 0);
    }

    #[test]
    fn a_hint_is_fitted_again_once_the_key_caps_are_left_out() {
        // The caps never fit; the hint does, with its gap, once they are gone.
        assert_eq!(fit_trailing(150.0, 30.0, 40.0, 160.0), (None, false));
        // Neither the caps nor any of the hint fits beside the label.
        assert_eq!(fit_trailing(36.0, 30.0, 40.0, 160.0), (Some(0.0), false));

        let item = PaletteItem::new("open")
            .detail("a detail")
            .hint("recent")
            .hint_keys(many_keys());
        let natural = sized_row(item.clone(), 800.0);
        let natural = &natural.rows[0];
        // Room for the label, the hint and part of the detail.
        let row_w = natural.label_size.width
            + DETAIL_GAP
            + natural.detail_size.width / 2.0
            + TRAIL_GAP
            + natural.hint_size.width;
        assert!(natural.keys_size.width > row_w, "the caps alone overflow");
        let w = sized_row(item, row_w + 2.0 * (PANEL_PAD + ROW_PAD_X));
        let row = &w.rows[0];
        assert_eq!(caps_painted(&w), 0);
        assert_eq!(row.hint_size, natural.hint_size, "the hint is whole");
        assert!(!label_cut(&w) && detail_cut(&w), "the detail gives way");
        let hint_x = w.row_rects[0].x1 - ROW_PAD_X - row.hint_size.width;
        let xs = row_glyph_xs(&w);
        assert!(xs.iter().any(|x| *x >= hint_x - 0.01), "{xs:?}");
    }

    #[test]
    fn many_key_caps_on_a_narrow_panel_leave_the_label_painted() {
        for width in [120.0, 160.0, 200.0, 240.0] {
            for item in [
                PaletteItem::new(LONG).hint_keys(many_keys()),
                PaletteItem::new(LONG).detail("x").hint_keys(many_keys()),
            ] {
                assert_label_reads(&sized_row(item, width));
            }
        }
    }

    #[test]
    fn rows_that_fit_keep_every_run_at_its_natural_place() {
        let item = PaletteItem::new("open")
            .detail("file")
            .hint("recent")
            .hint_keys(vec!["Ctrl".to_string(), "O".to_string()]);
        let wide = sized_row(item.clone(), 800.0);
        let sizes = |w: &CommandPaletteWidget| {
            let r = &w.rows[0];
            [r.label_size, r.detail_size, r.hint_size, r.keys_size]
        };
        let natural = sizes(&wide);
        let used: f64 = natural.iter().map(|s| s.width).sum();
        // The narrowest panel the row fits in.
        let gaps = 2.0 * (PANEL_PAD + ROW_PAD_X + TRAIL_GAP) + DETAIL_GAP;
        let tight = sized_row(item, used + gaps + 0.01);
        assert_eq!(sizes(&tight), natural);
        assert_close!(tight.row_rects[0].height(), wide.row_rects[0].height());
        assert_close!(tight.row_rects[0].y0, wide.row_rects[0].y0);
        assert_eq!(caps_painted(&tight), 2);
    }

    #[test]
    fn hits_and_scrolling_ignore_what_a_row_had_to_cut() {
        let list = |hint: &str| {
            let items = (0..40)
                .map(|i| {
                    PaletteItem::new(format!("Item {i} {LONG}"))
                        .hint(hint)
                        .hint_keys(many_keys())
                })
                .collect();
            let mut w = build_widget(&palette(items).width(200.0).max_height(300.0));
            layout(&mut w);
            w
        };
        let (mut cut, mut plain) = (list(LONG), list(""));
        assert_eq!(cut.row_rects, plain.row_rects);
        for w in [&mut cut, &mut plain] {
            let mut state = AppState::default();
            // The trailing edge of a row that dropped its hint still selects it.
            let row = w.row_rects[1];
            let (x, y) = (row.x1 - ROW_PAD_X, row.center().y);
            dispatch(w, &mut state, &ev(PointerPhase::Down, x, y));
            dispatch(w, &mut state, &ev(PointerPhase::Up, x, y));
            assert_eq!(state.selected, vec![1]);
            dispatch(w, &mut state, &key(NamedKey::End));
            assert_eq!(w.highlight(), Some(39));
            let shown = w.scrolled(w.row_rects[39]);
            assert!(shown.y0 >= w.viewport.y0 && shown.y1 <= w.viewport.y1 + 1e-9);
        }
        assert_close!(cut.scroll_y, plain.scroll_y);
    }

    #[test]
    fn a_panel_resize_cuts_and_restores_the_hint_and_key_caps() {
        let item = || {
            vec![
                PaletteItem::new(LONG)
                    .hint("a recent project")
                    .hint_keys(many_keys()),
            ]
        };
        let mut w = build_widget(&palette(item()));
        let sizes = |w: &CommandPaletteWidget| {
            let r = &w.rows[0];
            (r.label_size, r.hint_size, r.keys_size)
        };
        let mut seen = Vec::new();
        for area_w in [560.0, 330.0, 160.0, 560.0] {
            layout_in(&mut w, Size::new(area_w, 600.0));
            let mut fresh = build_widget(&palette(item()));
            layout_in(&mut fresh, Size::new(area_w, 600.0));
            assert_eq!(sizes(&w), sizes(&fresh), "at {area_w}");
            assert_label_reads(&w);
            seen.push(sizes(&w));
        }
        assert!(seen[1].1.width < seen[0].1.width, "the hint is cut first");
        assert_eq!(seen[1].2, seen[0].2, "while the caps stay whole");
        assert_eq!(seen[2].2, Size::ZERO);
        assert_eq!(seen[3], seen[0]);
    }
}
