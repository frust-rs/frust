//! Glyph modal dialog: a scrim + centered surface panel confirmation dialog —
//! the Glyph recipe over the existing navigator transparent-push modal plumbing.
//!
//! # Navigator-modal architecture (reuse, don't fork)
//!
//! A `GlyphDialog` is pushed as a **transparent navigator page** via
//! [`NavigatorController::push_with_options`], with a
//! [`BackPolicy`](frust::BackPolicy) and dismiss signal (below):
//! the page below stays visible under the scrim, and the navigator's modal
//! contract — input routed only to the top page, pointer capture / focus / IME
//! threaded through the page pod — is what makes it modal. [`show_glyph_dialog`]
//! wraps the push, wiring dismissal to removing its own page; nav is consumed
//! read-only. Enforcing "at most one dialog/overlay at a time" stays the app's
//! (or the navigator's) concern — a second transparent page just stacks.
//!
//! # Enter/exit staging (widget-internal, not a navigator transition)
//!
//! The dialog drives its **own** enter/exit animation from
//! `PaintCtx::frame_time` because its two moving parts stage *independently*:
//! the **panel** scales `0.94 → 1.0` over the spatial `enter` duration (220ms)
//! while the **scrim** cross-fades on its own clamped progress. One navigator
//! `Layer` (a single alpha + scale over the
//! whole page) cannot express that, so the staging lives here and the dialog is
//! pushed with [`TransitionSpec::NONE`] — navigator gives the modal contract,
//! widget gives the motion.
//!
//! Exit reverses over the faster `exit` duration (150ms) — "exits always faster
//! than entrances" (the Glyph design system's rule) — from wherever the enter
//! is, so a close mid-enter never jumps to full size; a close before the first
//! frame paints removes the dialog with no animation. A dismiss gesture does
//! **not** pop immediately: it flips the widget into its exit phase, and only on
//! completion is the app-supplied close callback
//! ([`on_close`](GlyphDialogView::on_close) / [`show_glyph_dialog`]'s auto-wired
//! removal of its own page) fired from [`GlyphDialogWidget::advance`] — during
//! paint, which is sound because the navigator merely enqueues the op, applied
//! on the next rebuild. [`show_glyph_dialog`] marks the page with a
//! [`PageToken`] and removes it with [`NavigatorController::pop_page`], never a
//! bare `pop()`, so a page the app pushed above the dialog while it was exiting
//! stays. Once the exit has begun the dialog is no longer interactive: it stays
//! modal, swallowing every press and key until its page is removed, but routes
//! nothing to its actions or its body/content slot, and a scrim tap starts no
//! second exit.
//!
//! # Actions, and the dismiss callback is state-free
//!
//! Action buttons are app-provided [`AnyView`]s ([`frust::ButtonStyle`]: a ghost
//! cancel + a danger/primary confirm) that pop the navigator **directly** on tap
//! (e.g. `controller.pop_with_result(PopResult::of(true))`), bypassing the exit
//! animation; only the scrim-tap / `Escape` *cancel* path plays the staging.
//!
//! Firing from paint makes that close callback a plain `Fn()` — not the material
//! dialog's `Fn(&mut State)`, a deliberate divergence. App state changes ride the
//! navigator's `on_result` instead (delivered with `&mut State` after the pop,
//! carrying the dialog's [`PopResult`]): an **action** pops with a value, a
//! **cancel** pops empty.
//!
//! # Body/content slot
//!
//! [`body`](GlyphDialogView::body) (supporting text) and
//! [`content`](GlyphDialogView::content) (an arbitrary app-provided
//! [`AnyView`]) share one slot between the title and the action row —
//! **`content` wins if both are set**, silently in debug and release (no panic,
//! no assert: a `.body()` call is simply shadowed). Reach for `content` when the
//! dialog needs more than static text; a text field is the motivating case.
//!
//! **Sizing:** the slot gets `body`'s own loose-width/unbounded-height
//! constraints (`BoxConstraints::loose(Size::new(w, f64::INFINITY))`), laying
//! out at its intrinsic height while the panel grows to fit. **A documented
//! limit, not a bug:** an oversized slot is never clipped or auto-scrolled, so
//! arbitrarily tall content can push the panel off the top/bottom of the
//! viewport — wrap genuinely unbounded content in your own scroller first.
//!
//! **Focus:** the slot is routed exactly like an action button — a `Down` that
//! hits it is hit-tested and forwarded via
//! [`frust::authoring::route_event_single`], and once it holds the recorded focus
//! path, `Key`/`Ime` events (focus-routed, never hit-tested) go straight to it
//! *before* the dialog's own Escape/dismiss handling gets a look. So a focused
//! [`TextInput`](frust::TextInput) inside `.content()` receives every keystroke;
//! only a key it declines (Escape, which a text field doesn't handle) falls
//! through to the dismiss check.
//!
//! **Blur without dismiss:** a `Down` that reaches neither an action nor a
//! slot — dead panel space: the padding, the title, the gaps — while the
//! content slot or the title's trailing slot *did* hold the live session ends
//! that session: the dialog publishes an
//! inactive IME surface, which the root reads as a full `release_focus_session`,
//! and drops the slot's focus link itself, so the field blurs and the platform
//! keyboard retracts. The dialog has to do both: it claims focus on every
//! `Down`, so the root never sees an unclaimed press to blur, and the slot's
//! router leaves a child's link alone on a press that claims nothing through it
//! (that decision is the root's, made at the end of the gesture). The dialog
//! itself stays open and stays focused (the barrier consumes the Down, and the
//! same dispatch's focus claim re-applies after the release —
//! `RenderRoot::event`'s documented ordering), so `Escape` keeps working
//! afterwards. Tapping dialog chrome is how a user dismisses the keyboard
//! without answering the dialog.
//!
//! # Focus on appear
//!
//! The dialog takes the focus session as it appears (an [`AppearFocus`] bound
//! before the content paints, so a field inside that autofocuses binds later
//! and keeps it), so Escape cancels and keys stop at the barrier with no press
//! first; it still re-claims focus on every `Down`. Until its exit lands it
//! registers a [`FocusScopeKey`], so focus goes back to the control that held
//! it as the dialog opened, whichever way the dialog closed.
//!
//! # Keyboard avoidance
//!
//! The panel centers in the **keyboard-free band**, not the whole window:
//! `WindowInsets::view_insets` (the fully-obscured edges — in practice the IME;
//! system bars live in `view_padding`) is read from [`LayoutCtx`] every layout
//! pass and shrinks the band the panel centers in, so an open keyboard slides
//! the panel up and its action row stays reachable. Insets are already a layout
//! input — a shell's `set_insets` flags LAYOUT — so the retraction re-centers
//! the panel by the same path, with no widget-side state.
//!
//! The panel's *height* is deliberately not clamped to the band: a panel taller
//! than the free space pins to the top and overflows downward, exactly the
//! documented overflow degrade an oversized content slot already has (above) —
//! wrap tall content in your own scroller.
//!
//! # `dismissable(bool)` + back-dismiss
//!
//! [`GlyphDialogView::dismissable`] (default `true`) is the single barrier flag
//! gating the scrim tap, `Escape`, and an Android back press together — `false`
//! disables all three (only an action button or an app-driven
//! `controller.pop()` can still close it) and [`show_glyph_dialog`] pushes with
//! [`BackPolicy::Veto`](frust::BackPolicy::Veto), consuming a
//! back press with no visible effect. `true` pushes
//! [`BackPolicy::DismissAnimated`](frust::BackPolicy::DismissAnimated):
//! `show_glyph_dialog` hands the widget the shared dismiss-signal cell
//! [`NavigatorController::request_back`] bumps on a back press, and the widget's
//! `paint` pass (`observe_dismiss_signal`, [`BackPolicy`]'s documented
//! observation seam) compares it against the last-seen value and calls
//! [`begin_exit`](GlyphDialogWidget::begin_exit) — the same staged exit a
//! scrim/Escape cancel drives, never an immediate raw pop.
//!
//! # Typeface
//!
//! The title and body are plain `text(..)` children opted into
//! `.themed_family(..)`: the title takes the live theme's `headlineSmall`
//! family and the body its `bodyMedium` family — Space Mono and IBM Plex Mono
//! under Glyph's own scale, the faces they always painted — resolved at
//! layout, so a theme swap repaints them in the new family. With no theme
//! threaded they fall back to `Text`'s own system family.
//!
//! # Semantics
//!
//! The dialog contributes one [`Role::Dialog`] container node with the accesskit
//! **modal** flag set, labelled by the title, with title/body-or-content/actions
//! as its accesskit children (mirroring `crate::material::dialog`); the
//! body/content slot forwards through [`ChildPod::semantics_child`] whichever of
//! `body`/`content` occupies it, so a `.content()` subtree's own semantics reach
//! the accessibility tree like any other child.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use frust::Theme;
use frust::authoring::Role;
use frust::authoring::text::{FontWeight, LineHeight, TextOverflow};
use frust::authoring::{
    AnyView, AppearFocus, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult,
    FocusScopeKey, InputEvent, Key, LayoutCtx, NamedKey, PaintCtx, PaintScene, PointerPhase,
    SemanticsCtx, View, ViewSeq, Widget, any,
};
use frust::{Curve, FrameTime};
use kurbo::{Affine, Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

use frust::Timing;
use frust::authoring::{ThemeTextColor, ThemeTextType};
use frust::text;
use frust::{BackPolicy, NavigatorController, PageToken, PopResult, PushOptions};
use frust::{TransitionDriver, TransitionSpec, make_driver};

use crate::list::with_alpha;
use crate::press::presses;
use crate::slot::reconcile_view_slot;
use crate::surface_common::{self, DurationToken, TimingFallback, cleared_ime_state};

/// Scrim opacity behind the panel at full enter (an original, hand-picked
/// value — a terminal-dark modal barrier, heavier than M3's 32% so the amber
/// panel reads against the void surface).
const SCRIM_ALPHA: f32 = 0.6;
/// Panel padding on all four edges, in logical px (an original, hand-picked
/// value — Glyph's roomy `--space-5` gutter).
const DIALOG_PADDING: f64 = 20.0;
/// Horizontal spacing between the title and its trailing slot, in logical px.
const TITLE_TRAILING_GAP: f64 = 12.0;
/// Vertical spacing between the title and body, in logical px.
const TITLE_BODY_GAP: f64 = 10.0;
/// Vertical spacing between the body and the action row, in logical px.
const BODY_ACTIONS_GAP: f64 = 20.0;
/// Horizontal spacing between adjacent action buttons, in logical px.
const ACTION_GAP: f64 = 10.0;
/// Minimum dialog panel width, in logical px.
const MIN_WIDTH: f64 = 300.0;
/// Default maximum dialog panel width, in logical px (see
/// [`GlyphDialogView::max_width`]).
const MAX_WIDTH: f64 = 480.0;
/// Breathing margin kept between the panel and the window's horizontal edges,
/// in logical px per side (an original, hand-picked value — Glyph's roomy
/// gutter family, slightly wider than the panel's own 20px `DIALOG_PADDING`).
/// On any window narrower than the width cap plus `2 * SCREEN_MARGIN` this
/// margin, not the cap, is what bounds the panel — every phone falls in that
/// range, so without it the panel goes full-bleed edge-to-edge.
const SCREEN_MARGIN: f64 = 24.0;

/// Unthemed-fallback panel corner radius — Glyph's `--radius-lg` (14px). A theme
/// resolves this from `shape.large`.
const RADIUS: f64 = 14.0;
/// Unthemed-fallback panel surface fill (Glyph dark `bg-raised` `#1e2430`). A
/// theme resolves this from `colors.surface_container_high`.
const CONTAINER: Color = Color::from_rgb8(0x1e, 0x24, 0x30);
/// Unthemed-fallback panel border (Glyph dark `border-bright`). A theme resolves
/// this from `colors.outline`.
const BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);
/// Panel border width, in logical px (`--border` = 1px).
const BORDER_WIDTH: f64 = 1.0;
/// Corner-rounding tolerance for the border stroke (mirrors
/// `crate::alert`'s constant).
const PATH_TOLERANCE: f64 = 0.1;
/// Unthemed-fallback scrim base color (a theme resolves this from `colors.scrim`).
const SCRIM: Color = Color::from_rgb8(0x00, 0x00, 0x00);
/// Unthemed-fallback chrome-level shadow (Glyph `--shadow-chrome`: a deep
/// `0 12px 32px` drop). A theme resolves this from `elevation.level5`.
const SHADOW_Y: f64 = 12.0;
const SHADOW_BLUR: f64 = 32.0;
const SHADOW_ALPHA: f32 = 0.45;

/// Title type: 15/700. Its family is the live theme's `headlineSmall` role
/// (Glyph's `display` family, Space Mono, under Glyph's own scale).
const TITLE_SIZE: f32 = 15.0;
const TITLE_WEIGHT: FontWeight = FontWeight::BOLD;
const TITLE_LINE_HEIGHT: f32 = 20.0;
/// Body type: 12.5, `fg-muted`. Its family is the live theme's `bodyMedium`
/// role (Glyph's `body` family, IBM Plex Mono, under Glyph's own scale).
const BODY_SIZE: f32 = 12.5;
const BODY_LINE_HEIGHT: f32 = 18.0;

/// Panel enter scale start (`0.94 → 1.0` over the spatial enter).
const ENTER_SCALE_START: f64 = 0.94;
/// Enter duration fallback (`durations.base` = 220ms) when no theme is threaded.
const ENTER_DURATION: Duration = Duration::from_millis(220);
/// Enter easing fallback (Glyph `spatial` cubic — an authored overshoot).
const ENTER_CURVE: Curve = Curve::Cubic(0.34, 1.35, 0.64, 1.0);
/// Exit duration fallback (`durations.fast` = 150ms; exits faster than entrances).
const EXIT_DURATION: Duration = Duration::from_millis(150);
/// Exit easing fallback (Glyph `exit` accelerate-out cubic).
const EXIT_CURVE: Curve = Curve::Cubic(0.4, 0.0, 1.0, 1.0);
/// `reduce_motion`'s collapsed crossfade duration (mirrors
/// `nav::transition::REDUCE_MOTION_DURATION`).
const REDUCE_MOTION_DURATION: Duration = Duration::from_millis(120);

/// The `(enter, exit)` [`Timing`]s for the current `reduce_motion` state: the
/// authored spatial/exit durations+curves, or both collapsed to a fast linear
/// crossfade (a hard accessibility rule).
fn resolve_timings(theme: Option<&Theme>) -> (Timing, Timing) {
    surface_common::resolve_timings(
        theme,
        REDUCE_MOTION_DURATION,
        DurationToken::Base,
        DurationToken::Fast,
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
        Some(t) => t.scheme().surface_container_high,
        None => CONTAINER,
    }
}

fn resolve_border(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().outline,
        None => BORDER,
    }
}

fn resolve_radius(theme: Option<&Theme>) -> f64 {
    match theme {
        Some(t) => t.shape.large,
        None => RADIUS,
    }
}

fn resolve_scrim(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().scrim,
        None => SCRIM,
    }
}

/// The `(y_offset, blur_std_dev, color)` chrome-level shadow triple: themed
/// `elevation.level5.shadow(brightness)`, or the unthemed fallback.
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

/// Coerce a possibly-infinite constraint dimension to a finite value.
fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

/// The title child view (15/700, `onSurface`, family from the theme's
/// `headlineSmall` role at layout — unthemed, `Text`'s own system family).
///
/// With a trailing slot present (`ellipsize`) the title is one line cut with
/// an ellipsis, so it yields width to the slot; without one it wraps as ever.
fn title_view<State: 'static>(s: &str, ellipsize: bool) -> AnyView<State> {
    let t = text(s.to_string())
        .size(TITLE_SIZE)
        .weight(TITLE_WEIGHT)
        .line_height(LineHeight::Absolute(TITLE_LINE_HEIGHT))
        .themed_family(ThemeTextType::HeadlineSmall);
    if ellipsize {
        any::<State, _>(t.max_lines(1).overflow(TextOverflow::Ellipsis))
    } else {
        any::<State, _>(t)
    }
}

/// The body child view (12.5, `onSurfaceVariant`, family from the theme's
/// `bodyMedium` role at layout — unthemed, `Text`'s own system family).
fn body_view<State: 'static>(s: &str) -> AnyView<State> {
    any::<State, _>(
        text(s.to_string())
            .size(BODY_SIZE)
            .line_height(LineHeight::Absolute(BODY_LINE_HEIGHT))
            .themed_role(ThemeTextColor::OnSurfaceVariant)
            .themed_family(ThemeTextType::BodyMedium),
    )
}

/// A state-free "close this dialog" callback — see the [module docs](self)'s
/// "Actions, and the dismiss callback is state-free" note.
type OnClose = Rc<dyn Fn()>;

/// A declarative Glyph modal dialog. See the [module docs](self).
pub struct GlyphDialogView<State: 'static> {
    title: Option<String>,
    /// A view laid out at the trailing edge of the title row — see
    /// [`title_trailing`](GlyphDialogView::title_trailing).
    title_trailing: Option<AnyView<State>>,
    /// Explicit `Role::Dialog` label — see
    /// [`semantics_label`](GlyphDialogView::semantics_label).
    semantics_label: Option<String>,
    body: Option<String>,
    /// Arbitrary body/content-slot widget — see
    /// [`content`](GlyphDialogView::content) and the [module docs](self)'s
    /// "Body/content slot" section. Wins over `body` when both are set.
    content: Option<AnyView<State>>,
    actions: Vec<AnyView<State>>,
    scrim_dismissible: bool,
    on_close: Option<OnClose>,
    dismissable: bool,
    /// The panel's width cap override — see
    /// [`max_width`](GlyphDialogView::max_width).
    max_width: Option<f64>,
    /// The shared back-press dismiss-signal cell (the `DismissAnimated`
    /// seam) — wired internally by [`show_glyph_dialog`], never part of the
    /// public builder surface (see the [module docs](self)).
    dismiss_signal: Option<Rc<Cell<u64>>>,
}

/// The resolved body/content slot for one frame — see
/// [`GlyphDialogView::body_slot`].
enum BodySlot<'a, State: 'static> {
    /// Neither `body` nor `content` is set.
    None,
    /// `body` text, rendered through [`body_view`].
    Text(&'a str),
    /// An app-provided [`content`](GlyphDialogView::content) view (wins over
    /// `body` when both are set).
    Content(&'a AnyView<State>),
}

impl<State: 'static> GlyphDialogView<State> {
    /// Resolve the body/content slot for this frame, applying the
    /// content-wins precedence documented on [`content`](Self::content): a
    /// `.body()` call is simply shadowed (never a panic, live or in a debug
    /// build) when `.content()` is also set.
    fn body_slot(&self) -> BodySlot<'_, State> {
        if let Some(c) = &self.content {
            BodySlot::Content(c)
        } else if let Some(b) = &self.body {
            BodySlot::Text(b.as_str())
        } else {
            BodySlot::None
        }
    }
}

/// Create an empty Glyph dialog. Chain [`title`](GlyphDialogView::title)/
/// [`body`](GlyphDialogView::body)/[`action`](GlyphDialogView::action) to fill
/// it. Shown through [`show_glyph_dialog`], the dialog's own page is removed
/// for you when it closes; [`on_close`](GlyphDialogView::on_close) is then only
/// an after-the-fact hook and must not pop. Hosted by the app itself, `on_close`
/// is where the app removes the dialog view.
pub fn glyph_dialog<State: 'static>() -> GlyphDialogView<State> {
    GlyphDialogView {
        title: None,
        title_trailing: None,
        semantics_label: None,
        body: None,
        content: None,
        actions: Vec::new(),
        scrim_dismissible: true,
        on_close: None,
        dismissable: true,
        max_width: None,
        dismiss_signal: None,
    }
}

/// PascalCase alias for [`glyph_dialog`], matching the widget-fn vocabulary.
#[allow(non_snake_case)]
pub fn GlyphDialog<State: 'static>() -> GlyphDialogView<State> {
    glyph_dialog()
}

impl<State: 'static> GlyphDialogView<State> {
    /// Set the dialog title (`onSurface`; family from the theme's
    /// `headlineSmall` role — Glyph's display family, Space Mono).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Place a view (a logo, a session name) at the trailing edge of the
    /// title row, vertically centred with the title. The title takes the
    /// remaining width and ellipsizes on one line; without a title the slot
    /// still occupies a title row. Its children receive pointer and key input
    /// like the body does, and none once the dialog is exiting.
    pub fn title_trailing(mut self, trailing: impl View<State>) -> Self {
        self.title_trailing = Some(AnyView::new(trailing));
        self
    }

    /// Set the `Role::Dialog` accessibility label explicitly (for a dialog
    /// with no string title). Wins over the title when both are set; the
    /// title string stays the label otherwise.
    pub fn semantics_label(mut self, label: impl Into<String>) -> Self {
        self.semantics_label = Some(label.into());
        self
    }

    /// Set the dialog supporting text (`onSurfaceVariant`; family from the
    /// theme's `bodyMedium` role — Glyph's body family, IBM Plex Mono).
    ///
    /// Shares its slot with [`content`](Self::content) — **`content` wins if
    /// both are set** (see the [module docs](self)'s "Body/content slot"
    /// section); this call is otherwise unaffected by whether `content` is
    /// also set later in the chain.
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Set arbitrary widget content in the body slot — the first-class
    /// escape hatch for content `.body()`'s plain-text slot can't express
    /// (the motivating case: a text field inside the dialog).
    ///
    /// Shares its slot with [`body`](Self::body) — **`content` wins if both
    /// are set**, silently (no panic, no assert, in debug or release). See
    /// the [module docs](self)'s "Body/content slot" section for the
    /// sizing/overflow and focus contract.
    pub fn content(mut self, content: impl View<State>) -> Self {
        self.content = Some(AnyView::new(content));
        self
    }

    /// Replace the trailing action row (app-provided buttons, in reading order —
    /// the last sits closest to the trailing edge).
    pub fn actions<M>(mut self, actions: impl ViewSeq<State, M>) -> Self {
        self.actions.clear();
        actions.extend_views(&mut self.actions);
        self
    }

    /// Append one action button to the trailing action row.
    pub fn action(mut self, action: impl View<State>) -> Self {
        self.actions.push(AnyView::new(action));
        self
    }

    /// Whether a tap on the scrim (outside the panel) cancels the dialog
    /// (default `true`). Set `false` for a dialog the user must answer via an
    /// action.
    pub fn scrim_dismissible(mut self, dismissible: bool) -> Self {
        self.scrim_dismissible = dismissible;
        self
    }

    /// Whether this dialog can be dismissed by the user at all — the scrim
    /// tap, `Escape`, and an Android back press (default `true`, Flutter's
    /// `barrierDismissible` parity — see the [module docs](self)). `false`
    /// disables all three; only an explicit action button or an app-driven
    /// `controller.pop()` still closes it. Combines with
    /// [`scrim_dismissible`](Self::scrim_dismissible) (both must allow a scrim
    /// tap to cancel).
    pub fn dismissable(mut self, dismissable: bool) -> Self {
        self.dismissable = dismissable;
        self
    }

    /// Cap the panel's width, in logical px, in place of the default 480. The
    /// panel is still sized to its content and still keeps the screen margin,
    /// so a narrower area wins. `None`, a non-finite value or a value that is
    /// not positive means the default.
    pub fn max_width(mut self, max_width: impl Into<Option<f64>>) -> Self {
        self.max_width = max_width.into().filter(|w| w.is_finite() && *w > 0.0);
        self
    }

    /// Set the state-free close callback — invoked once, from paint, when the
    /// exit animation completes after a scrim/Escape cancel.
    ///
    /// When the dialog is shown through [`show_glyph_dialog`], its own page is
    /// removed for you (`pop_page`, enqueued first) and this callback runs
    /// afterwards, so it must NOT pop: doing so would remove the page beneath
    /// the dialog as well. When the app hosts the dialog view itself, this is
    /// where it removes the dialog (for example `controller.pop()`).
    pub fn on_close<F: Fn() + 'static>(mut self, on_close: F) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }
}

/// Push `build`'s dialog as a transparent navigator page (the page below stays
/// visible under the scrim), and register `on_result` for the value the dialog
/// pops with. The scrim/Escape cancel is wired to removing the dialog's own
/// page (an empty [`PopResult`]) **composed** with any
/// [`on_close`](GlyphDialogView::on_close) `build`'s view already carries: the
/// removal is enqueued first, then the caller's callback runs, each exactly
/// once. A page pushed above the dialog while it exits is left alone. An action
/// pops with a value via `controller.pop_with_result(..)`.
///
/// The dialog is pushed with [`TransitionSpec::NONE`] — the navigator supplies
/// the modal contract, the widget supplies its own enter/exit staging (see the
/// [module docs](self)).
///
/// ```ignore
/// show_glyph_dialog(
///     &state.nav,
///     || glyph_dialog().title("Delete?").body("This can't be undone.").action(confirm_button),
///     |state: &mut State, result: PopResult| {
///         state.confirmed = result.take::<bool>().unwrap_or(false);
///     },
/// );
/// ```
pub fn show_glyph_dialog<State, B, R>(
    controller: &NavigatorController<State>,
    build: B,
    on_result: R,
) where
    State: 'static,
    B: Fn() -> GlyphDialogView<State> + 'static,
    R: Fn(&mut State, PopResult) + 'static,
{
    let close_ctrl = controller.clone();
    // Peeked once, at show-time: the back policy/dismiss-signal wiring is
    // fixed for the life of this pushed page (mirrors the back-press seam's push-time
    // `PushOptions` contract), even though `build` is re-invoked on every
    // later navigator rebuild to diff the page's content.
    let dismissable = build().dismissable;
    let signal = dismissable.then(|| Rc::new(Cell::new(0u64)));
    let widget_signal = signal.clone();
    // Marks this page, so the exit removes exactly it: by the time the exit
    // lands, the app may have pushed another page on top, which a bare
    // `pop()` would take instead.
    let token = PageToken::new();
    let mut options = PushOptions::transparent()
        .transition(TransitionSpec::NONE)
        .back(if dismissable {
            BackPolicy::DismissAnimated
        } else {
            BackPolicy::Veto
        })
        .on_result(on_result)
        .token(token.clone());
    if let Some(sig) = &signal {
        options = options.dismiss_signal(sig.clone());
    }
    controller.push_with_options(
        move || {
            let ctrl = close_ctrl.clone();
            let token = token.clone();
            let mut view = build();
            // Compose, never clobber: the caller's own `on_close` survives the
            // wiring, and runs after the removal it is composed with.
            let caller_close = view.on_close.take();
            let mut view = view.on_close(move || {
                ctrl.pop_page(&token);
                if let Some(on_close) = &caller_close {
                    on_close();
                }
            });
            view.dismiss_signal = widget_signal.clone();
            any::<State, _>(view)
        },
        options,
    );
}

/// The dialog's enter/exit lifecycle phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Animating in (panel `0.94 → 1.0`, scrim fading in).
    Enter,
    /// Fully shown, at rest.
    Shown,
    /// Animating out after a scrim/Escape cancel.
    Exit,
    /// Exit complete; the close callback has fired and the page will be popped.
    Dismissed,
}

/// The retained widget for a [`GlyphDialogView`]. See the [module docs](self).
pub struct GlyphDialogWidget {
    title: Option<ChildPod>,
    title_text: Option<String>,
    /// The trailing slot of the title row.
    title_trailing: Option<ChildPod>,
    /// Explicit dialog label; wins over `title_text`.
    semantics_label: Option<String>,
    /// The body/content slot — either the built `body` text
    /// ([`body_view`]) or an app-provided [`GlyphDialogView::content`] view,
    /// whichever [`BodySlot`] resolved to (see the [module docs](self)'s
    /// "Body/content slot" section). Routed for events, painted, and
    /// forwarded for semantics exactly like `title`/an action — the widget
    /// never needs to know which of the two occupies it.
    body: Option<ChildPod>,
    /// `body`'s source text, `Some` only when the slot is currently holding
    /// `body_view` text (not an app [`GlyphDialogView::content`] view).
    body_text: Option<String>,
    actions: Vec<ChildPod>,
    scrim_dismissible: bool,
    on_close: Option<OnClose>,
    dismissable: bool,
    /// The panel's width cap override (see [`GlyphDialogView::max_width`]).
    max_width: Option<f64>,
    /// The shared back-press dismiss-signal cell (the `DismissAnimated`
    /// seam) — see [`observe_dismiss_signal`](Self::observe_dismiss_signal).
    dismiss_signal: Option<Rc<Cell<u64>>>,
    /// The last generation observed from `dismiss_signal` (0 with no signal
    /// wired, or a `Veto`/non-dismissable dialog).
    last_seen_dismiss: u64,
    /// The centered panel rect in the widget's own local coordinate space.
    panel: Rect,
    phase: Phase,
    /// The enter/exit progress driver — lazily built on the first paint that
    /// sees the phase (rebuild has no theme to resolve a [`Timing`] from).
    driver: Option<TransitionDriver>,
    /// The progress the exit ramps down from: the enter progress at the
    /// close. `None` once exiting means the close came before any enter frame
    /// painted, so the dialog leaves without animation.
    exit_from: Option<f64>,
    /// A scrim/panel-background press is in flight (the modal barrier captured
    /// the pointer).
    scrim_captured: bool,
    /// Whether that press started outside the panel (only an outside press
    /// released outside cancels).
    scrim_down_outside: bool,
    /// Takes the focus session as the dialog appears (see the [module
    /// docs](self)'s "Focus on appear"). Built with the widget, and every
    /// pushed dialog is a fresh widget, so each open is a fresh edge.
    appear: AppearFocus,
    /// The focus-return scope registered every paint until the exit lands.
    focus_scope: FocusScopeKey,
}

/// Reconcile the title child in place. The `bool` says whether a trailing slot
/// is present, which switches the title to one ellipsized line.
fn reconcile_title<State: 'static>(
    prev: Option<(&String, bool)>,
    next: Option<(&String, bool)>,
    pod: &mut Option<ChildPod>,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    let prev_view = prev.map(|(s, e)| title_view::<State>(s.as_str(), e));
    let next_view = next.map(|(s, e)| title_view::<State>(s.as_str(), e));
    let mut flags = reconcile_view_slot(prev_view.as_ref(), next_view.as_ref(), pod, ctx);
    if let (Some((_, ea)), Some((_, eb))) = (prev, next)
        && ea != eb
    {
        flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
    }
    flags
}

/// Reconcile the body/content slot in place, applying the content-wins
/// precedence documented on [`GlyphDialogView::content`].
///
/// Unlike [`reconcile_title`] (a plain optional string),
/// this slot's `Some` case can be either `body` text or an app-provided
/// [`AnyView`] — a transition between any two of the three states (none,
/// text, content) is handled the same way `Some(a) -> Some(b)` handles a
/// same-string no-op or a text edit: [`frust::authoring::rebuild_child`]
/// delegates to `AnyView`'s own type-erased rebuild, which tears down and
/// rebuilds the child on a concrete-type mismatch (text ↔ content, or
/// content ↔ a *different* content view) and mutates in place otherwise —
/// this function only has to decide when the pod itself is born or dies.
fn reconcile_body_slot<State: 'static>(
    prev: &GlyphDialogView<State>,
    next: &GlyphDialogView<State>,
    pod: &mut Option<ChildPod>,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    match (prev.body_slot(), next.body_slot()) {
        (BodySlot::None, BodySlot::None) => ChangeFlags::NONE,
        (BodySlot::None, BodySlot::Text(s)) => {
            *pod = Some(frust::authoring::build_child(&body_view::<State>(s), ctx));
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (BodySlot::None, BodySlot::Content(v)) => {
            *pod = Some(frust::authoring::build_child(v, ctx));
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (BodySlot::Text(s), BodySlot::None) => {
            if let Some(p) = pod.as_mut() {
                frust::authoring::teardown_child(&body_view::<State>(s), p, ctx);
            }
            *pod = None;
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (BodySlot::Content(_), BodySlot::None) => {
            if let (Some(v), Some(p)) = (&prev.content, pod.as_mut()) {
                frust::authoring::teardown_child(v, p, ctx);
            }
            *pod = None;
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        }
        (BodySlot::Text(a), BodySlot::Text(b)) => match pod.as_mut() {
            Some(p) => frust::authoring::rebuild_child(
                &body_view::<State>(a),
                &body_view::<State>(b),
                p,
                ctx,
            ),
            None => ChangeFlags::NONE,
        },
        (BodySlot::Text(a), BodySlot::Content(v)) => match pod.as_mut() {
            Some(p) => frust::authoring::rebuild_child(&body_view::<State>(a), v, p, ctx),
            None => ChangeFlags::NONE,
        },
        (BodySlot::Content(_), BodySlot::Text(b)) => match pod.as_mut() {
            Some(p) => {
                let pv = prev
                    .content
                    .as_ref()
                    .expect("BodySlot::Content implies `content` is set");
                frust::authoring::rebuild_child(pv, &body_view::<State>(b), p, ctx)
            }
            None => ChangeFlags::NONE,
        },
        (BodySlot::Content(_), BodySlot::Content(_)) => match pod.as_mut() {
            Some(p) => {
                let pv = prev
                    .content
                    .as_ref()
                    .expect("BodySlot::Content implies `content` is set");
                let nv = next
                    .content
                    .as_ref()
                    .expect("BodySlot::Content implies `content` is set");
                frust::authoring::rebuild_child(pv, nv, p, ctx)
            }
            None => ChangeFlags::NONE,
        },
    }
}

impl<State: 'static> View<State> for GlyphDialogView<State> {
    type Element = GlyphDialogWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphDialogWidget {
        GlyphDialogWidget {
            title: self.title.as_ref().map(|s| {
                frust::authoring::build_child(
                    &title_view::<State>(s, self.title_trailing.is_some()),
                    ctx,
                )
            }),
            title_text: self.title.clone(),
            title_trailing: self
                .title_trailing
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            semantics_label: self.semantics_label.clone(),
            body: match self.body_slot() {
                BodySlot::None => None,
                BodySlot::Text(s) => {
                    Some(frust::authoring::build_child(&body_view::<State>(s), ctx))
                }
                BodySlot::Content(v) => Some(frust::authoring::build_child(v, ctx)),
            },
            body_text: match self.body_slot() {
                BodySlot::Text(s) => Some(s.to_string()),
                _ => None,
            },
            actions: self
                .actions
                .iter()
                .map(|v| frust::authoring::build_child(v, ctx))
                .collect(),
            scrim_dismissible: self.scrim_dismissible,
            on_close: self.on_close.clone(),
            dismissable: self.dismissable,
            max_width: self.max_width,
            dismiss_signal: self.dismiss_signal.clone(),
            last_seen_dismiss: self.dismiss_signal.as_ref().map(|s| s.get()).unwrap_or(0),
            panel: Rect::ZERO,
            phase: Phase::Enter,
            driver: None,
            exit_from: None,
            scrim_captured: false,
            scrim_down_outside: false,
            appear: AppearFocus::new(),
            focus_scope: FocusScopeKey::new(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphDialogWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        flags |= reconcile_title::<State>(
            prev.title
                .as_ref()
                .map(|t| (t, prev.title_trailing.is_some())),
            self.title
                .as_ref()
                .map(|t| (t, self.title_trailing.is_some())),
            &mut element.title,
            ctx,
        );
        element.title_text = self.title.clone();
        flags |= reconcile_view_slot(
            prev.title_trailing.as_ref(),
            self.title_trailing.as_ref(),
            &mut element.title_trailing,
            ctx,
        );
        element.semantics_label = self.semantics_label.clone();
        flags |= reconcile_body_slot(prev, self, &mut element.body, ctx);
        element.body_text = match self.body_slot() {
            BodySlot::Text(s) => Some(s.to_string()),
            _ => None,
        };

        let prev_views: Vec<&AnyView<State>> = prev.actions.iter().collect();
        let next_views: Vec<&AnyView<State>> = self.actions.iter().collect();
        flags |= frust::authoring::rebuild_children(
            &prev_views,
            &next_views,
            &mut element.actions,
            ctx,
            |view: &&AnyView<State>| *view,
            |_| None,
        );

        element.scrim_dismissible = self.scrim_dismissible;
        // Closures aren't comparable; reinstall the close adapter unconditionally.
        element.on_close = self.on_close.clone();
        element.dismissable = self.dismissable;
        if element.max_width != self.max_width {
            element.max_width = self.max_width;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        // The dismiss-signal cell's identity is fixed at push time (see
        // `show_glyph_dialog`); reinstalling it here never disturbs
        // `last_seen_dismiss`.
        element.dismiss_signal = self.dismiss_signal.clone();
        flags
    }

    fn teardown(&self, element: &mut GlyphDialogWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(s), Some(p)) = (&self.title, element.title.as_mut()) {
            frust::authoring::teardown_child(
                &title_view::<State>(s, self.title_trailing.is_some()),
                p,
                ctx,
            );
        }
        if let (Some(v), Some(p)) = (&self.title_trailing, element.title_trailing.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        match (self.body_slot(), element.body.as_mut()) {
            (BodySlot::Text(s), Some(p)) => {
                frust::authoring::teardown_child(&body_view::<State>(s), p, ctx);
            }
            (BodySlot::Content(v), Some(p)) => {
                frust::authoring::teardown_child(v, p, ctx);
            }
            _ => {}
        }
        for (view, pod) in self.actions.iter().zip(element.actions.iter_mut()) {
            frust::authoring::teardown_child(view, pod, ctx);
        }
    }
}

impl GlyphDialogWidget {
    /// Begin the exit animation (a scrim/Escape cancel). Idempotent: only a
    /// `Enter`/`Shown` dialog can start exiting. The exit starts from wherever
    /// the enter is, so a close mid-enter never jumps to full size first.
    fn begin_exit(&mut self) {
        self.exit_from = match self.phase {
            // No enter driver yet: no enter frame has painted.
            Phase::Enter => self.driver.as_ref().map(TransitionDriver::value),
            Phase::Shown => Some(1.0),
            Phase::Exit | Phase::Dismissed => return,
        };
        self.phase = Phase::Exit;
        self.driver = None;
    }

    /// The exit landed before the dialog ever painted, so nothing is drawn.
    fn closed_unseen(&self) -> bool {
        self.phase == Phase::Dismissed && self.exit_from.is_none()
    }

    /// Whether a dismissal has begun (`Exit`) or landed (`Dismissed`): the
    /// dialog takes no more input into its actions or its body/content slot.
    fn is_exiting(&self) -> bool {
        matches!(self.phase, Phase::Exit | Phase::Dismissed)
    }

    /// Observe the shared back-press dismiss-signal cell (see the
    /// `dismiss_signal` field docs) and begin the exit staging exactly once
    /// per bump — the `BackPolicy::DismissAnimated` seam's widget-side half
    /// (`nav::navigator::BackPolicy`'s documented observation seam). A back
    /// request flags `PAINT`, so this always runs before the next frame is
    /// shown.
    fn observe_dismiss_signal(&mut self) {
        if let Some(signal) = &self.dismiss_signal {
            let current = signal.get();
            if current != self.last_seen_dismiss {
                self.last_seen_dismiss = current;
                self.begin_exit();
            }
        }
    }

    /// Advance the enter/exit phase machine to frame time `now`, returning the
    /// `(panel_scale, scrim_fraction)` to paint at plus whether the widget is
    /// still animating. Factored out of `paint` so the full timeline is drivable
    /// with synthetic [`FrameTime`]s in a unit test (mirrors
    /// `crate::toast`'s `advance`).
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
                    if let Some(on_close) = &self.on_close {
                        on_close();
                    }
                }
                (scale, p.clamp(0.0, 1.0) as f32, !done)
            }
            Phase::Dismissed => (ENTER_SCALE_START, 0.0, false),
        }
    }
}

impl Widget for GlyphDialogWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let area_w = finite_or_zero(bc.max().width);
        let area_h = finite_or_zero(bc.max().height);

        // The keyboard-free band the panel centers inside (see the [module
        // docs](self)'s "Keyboard avoidance" section). `view_insets` is the
        // *fully-obscured* edge set — in practice the IME, never the system
        // bars, which live in `view_padding` (`frust_core::WindowInsets`) — so
        // the vertical band shrinks exactly by the open keyboard. Read fresh
        // every layout pass, the same way `SafeArea`/`glyph::appbar` read
        // theirs: a shell's `set_insets` flags LAYOUT itself, so the panel
        // re-centers on the keyboard's way up *and* its way down with no
        // widget-side state and no animation of our own.
        let view_insets = ctx.window_insets().view_insets;
        let free_top = view_insets.top.clamp(0.0, area_h);
        let free_bottom = (area_h - view_insets.bottom).clamp(free_top, area_h);
        let free_h = free_bottom - free_top;

        let width_cap = self.max_width.unwrap_or(MAX_WIDTH);
        let panel_max_w = (area_w - 2.0 * SCREEN_MARGIN).clamp(0.0, width_cap);
        let content_max_w = (panel_max_w - 2.0 * DIALOG_PADDING).max(0.0);
        let child_bc = BoxConstraints::loose(Size::new(content_max_w, f64::INFINITY));

        let mut content_w: f64 = 0.0;
        // The trailing slot lays out first: the title takes what it leaves.
        let trailing_size = self
            .title_trailing
            .as_mut()
            .map(|p| p.layout_child(ctx, &child_bc));
        let title_bc = match trailing_size {
            Some(ts) => BoxConstraints::loose(Size::new(
                (content_max_w - ts.width - TITLE_TRAILING_GAP).max(0.0),
                f64::INFINITY,
            )),
            None => child_bc,
        };
        let title_size = self.title.as_mut().map(|p| p.layout_child(ctx, &title_bc));
        let has_title_row = title_size.is_some() || trailing_size.is_some();
        let title_row_h = title_size
            .map_or(0.0, |s| s.height)
            .max(trailing_size.map_or(0.0, |s| s.height));
        let mut row_w = title_size.map_or(0.0, |s| s.width);
        if let Some(ts) = trailing_size {
            if title_size.is_some() {
                row_w += TITLE_TRAILING_GAP;
            }
            row_w += ts.width;
        }
        content_w = content_w.max(row_w);
        let body_size = self.body.as_mut().map(|p| {
            let s = p.layout_child(ctx, &child_bc);
            content_w = content_w.max(s.width);
            s
        });

        let mut actions_w: f64 = 0.0;
        let mut actions_h: f64 = 0.0;
        for (i, pod) in self.actions.iter_mut().enumerate() {
            let s = pod.layout_child(ctx, &child_bc);
            if i > 0 {
                actions_w += ACTION_GAP;
            }
            actions_w += s.width;
            actions_h = actions_h.max(s.height);
        }
        if !self.actions.is_empty() {
            content_w = content_w.max(actions_w);
        }

        // The margin wins over MIN_WIDTH's own floor: on a window narrower than
        // `MIN_WIDTH + 2 * SCREEN_MARGIN`, MIN_WIDTH would sit above panel_max_w
        // and invert this clamp, so the lower bound shrinks to panel_max_w
        // instead of pushing the panel back out to full bleed.
        let lower = MIN_WIDTH.min(panel_max_w);
        let panel_w = (content_w + 2.0 * DIALOG_PADDING).clamp(lower, panel_max_w);

        let mut y = DIALOG_PADDING;
        let mut title_y = 0.0;
        let mut body_y = 0.0;
        let mut actions_y = 0.0;
        if has_title_row {
            title_y = y;
            y += title_row_h;
        }
        if let Some(s) = body_size {
            if has_title_row {
                y += TITLE_BODY_GAP;
            }
            body_y = y;
            y += s.height;
        }
        if !self.actions.is_empty() {
            if has_title_row || body_size.is_some() {
                y += BODY_ACTIONS_GAP;
            }
            actions_y = y;
            y += actions_h;
        }
        y += DIALOG_PADDING;
        let panel_h = y;

        let panel_x = ((area_w - panel_w) / 2.0).max(0.0);
        // Centered in the keyboard-free band, not the whole window — with no
        // insets pushed the band *is* the window and this is the previous
        // `(area_h - panel_h) / 2.0` exactly. A panel taller than the band
        // pins to the top (the `max(0.0)`) and overflows downward, which is
        // the same documented overflow degrade an oversized content slot
        // already has (the [module docs](self)'s "Body/content slot"): the
        // panel is never clipped or auto-scrolled, so its own height is
        // deliberately NOT clamped to the band.
        let panel_y = (free_top + (free_h - panel_h) / 2.0).max(0.0);
        self.panel = Rect::new(panel_x, panel_y, panel_x + panel_w, panel_y + panel_h);

        if let (Some(p), Some(s)) = (self.title.as_mut(), title_size) {
            let dy = (title_row_h - s.height) / 2.0;
            p.set_origin(Point::new(panel_x + DIALOG_PADDING, panel_y + title_y + dy));
        }
        if let (Some(p), Some(s)) = (self.title_trailing.as_mut(), trailing_size) {
            let dy = (title_row_h - s.height) / 2.0;
            p.set_origin(Point::new(
                panel_x + panel_w - DIALOG_PADDING - s.width,
                panel_y + title_y + dy,
            ));
        }
        if let Some(p) = self.body.as_mut() {
            p.set_origin(Point::new(panel_x + DIALOG_PADDING, panel_y + body_y));
        }
        let mut ax = panel_x + panel_w - DIALOG_PADDING;
        for pod in self.actions.iter_mut().rev() {
            let w = pod.size().width;
            ax -= w;
            pod.set_origin(Point::new(ax, panel_y + actions_y));
            ax -= ACTION_GAP;
        }

        bc.constrain(Size::new(area_w, area_h))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.observe_dismiss_signal();
        // Read before the exit can land below, so the scope is held through
        // the paint that fires the close and ends on the next one.
        let scope_open = self.phase != Phase::Dismissed;
        let (enter, exit) = resolve_timings(Theme::from_paint_ctx(ctx));
        let (scale, scrim_frac, animating) = self.advance(ctx.frame_time(), enter, exit);
        // Before the content paints: the scope first, so it records the
        // opener; then the host's own bind, so a field inside that
        // autofocuses binds later and wins.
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

        // Scrim fills the whole area (the modal barrier) — its own fade, never
        // scaled with the panel.
        let scrim = with_alpha(resolve_scrim(theme), SCRIM_ALPHA * scrim_frac);
        scene.fill_rect(ctx.origin(), ctx.size(), scrim);

        // The panel scales about its own center; the scrim above did not.
        let panel_origin = Point::new(
            ctx.origin().x + self.panel.x0,
            ctx.origin().y + self.panel.y0,
        );
        let panel_size = Size::new(self.panel.width(), self.panel.height());
        let center = Point::new(
            panel_origin.x + panel_size.width / 2.0,
            panel_origin.y + panel_size.height / 2.0,
        );
        let transform = Affine::translate((center.x, center.y))
            * Affine::scale(scale)
            * Affine::translate((-center.x, -center.y));
        scene.push_transform(transform);

        let (shadow_y, shadow_blur, shadow_color) = resolve_shadow(theme);
        let radius = resolve_radius(theme);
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

        if let Some(p) = self.title.as_mut() {
            p.paint_child(ctx, scene);
        }
        if let Some(p) = self.title_trailing.as_mut() {
            p.paint_child(ctx, scene);
        }
        if let Some(p) = self.body.as_mut() {
            p.paint_child(ctx, scene);
        }
        for pod in &mut self.actions {
            pod.paint_child(ctx, scene);
        }
        scene.pop_transform();

        // Keep frames coming while animating, and for one frame past Dismissed
        // so the rebuild that applies the pop actually runs.
        if animating || self.phase == Phase::Dismissed {
            ctx.request_frame();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Claim focus on every Down. Load-bearing TWICE over: the root treats a
        // Down that bubbles no claim as a blur (`release_focus_session` drops
        // focus + IME state), so the re-claim is what keeps the session alive
        // while this dialog is up; and the claim is also the dialog's *own* key
        // chain — `Key`/`Ime` are focus-routed, never hit-tested, so a dialog
        // whose pod is not focused never sees `Escape` at all. Re-claiming while
        // already focused is a change-guarded no-op (no generation bump) — do
        // not add a claim-once guard, it kills the session on the second tap.
        let pointer_down = matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Down);
        if pointer_down {
            ctx.request_focus();
        }
        // Whether the body/content slot or the title's trailing slot owned the
        // live focus/IME session on the way *into* this Down. Snapshotted
        // before any routing, so the answer describes the session this press
        // found. The live link, composed with `ctx.has_focus()`, never the raw
        // slot flag, per CODE_STANDARDS' focus rule: a flag the session already
        // stranded, or one under an already-blurred ancestor, must not let this
        // dialog release somebody else's session.
        let slot_held = |pod: &Option<ChildPod>| {
            pointer_down && ctx.has_focus() && pod.as_ref().is_some_and(ChildPod::holds_live_focus)
        };
        let body_held_session = slot_held(&self.body);
        let trailing_held_session = slot_held(&self.title_trailing);
        let content_held_session = body_held_session || trailing_held_session;
        // An exiting dialog stays modal until its page is removed, but is no
        // longer interactive: user input is swallowed here, before any action
        // or the body/content slot sees it, and never passed to the page below;
        // no scrim press is armed, so no second exit can start. A broadcast is
        // not user input and still reaches the children. A Cancel reaches them
        // too, so a gesture in flight when the exit began can release (a
        // Cancel activates nothing), and an Up or Cancel ends a scrim press.
        if self.is_exiting() && !event.is_broadcast() {
            if let InputEvent::Pointer(p) = event {
                if matches!(p.phase, PointerPhase::Up | PointerPhase::Cancel) {
                    self.scrim_captured = false;
                }
                if p.phase == PointerPhase::Cancel {
                    frust::authoring::route_event(&mut self.actions, ctx, event);
                    if let Some(pod) = self.title_trailing.as_mut() {
                        frust::authoring::route_event_single(pod, ctx, event);
                    }
                    if let Some(pod) = self.body.as_mut() {
                        frust::authoring::route_event_single(pod, ctx, event);
                    }
                }
            }
            return EventResult::Handled;
        }
        // An action already capturing (or freshly hit) consumes the event first.
        if frust::authoring::route_event(&mut self.actions, ctx, event) == EventResult::Handled {
            return EventResult::Handled;
        }
        // The title row's trailing slot routes like the body does.
        if let Some(pod) = self.title_trailing.as_mut()
            && frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled
        {
            return EventResult::Handled;
        }
        // The body/content slot is next — this is what lets a focused
        // `TextInput` inside `.content()` receive every keystroke (focus-routed
        // `Key`/`Ime`) or a drag (an already-captured pointer), *before* the
        // Escape/scrim handling below gets a look. A key the slot declines
        // (Escape, since a text field doesn't handle it) falls through as
        // documented in the [module docs](self)'s "Body/content slot" section.
        if let Some(pod) = self.body.as_mut()
            && frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled
        {
            return EventResult::Handled;
        }
        // Escape (focused from the dialog's first frames, see the module docs'
        // "Focus on appear") begins the exit/cancel — gated by `dismissable`
        // (a non-dismissable dialog ignores it, same as the scrim).
        if let InputEvent::Key(key_event) = event {
            if self.dismissable && key_event.key == Key::Named(NamedKey::Escape) {
                self.begin_exit();
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        // Everything else is the modal barrier.
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        match p.phase {
            PointerPhase::Down => {
                let down_outside = !self.panel.contains(p.position);
                // Dead panel space (padding, the title, the gaps): this Down
                // reached neither an action nor a slot, yet the content or the
                // title-trailing slot held the live session — so it is a blur
                // *inside* the dialog. End that session with an inactive publish
                // (the same primitive the navigator's post-pop
                // `cleared_ime_state` and `PatternSwitcher` use; the root reads
                // an inactive surface as a full `release_focus_session`, and
                // does so *before* it applies this dispatch's own focus claim —
                // `RenderRoot::event`'s documented ordering). Net effect: the
                // field blurs and the keyboard retracts, while the dialog keeps
                // both its focus link (so `Escape` still routes) and its panel
                // (a dead-space tap is not a dismiss — the barrier below still
                // consumes the Down, so nothing reaches the page underneath).
                //
                // The scrim is deliberately excluded (`!scrim_down_outside`):
                // outside-Down behavior is unchanged, and a scrim tap that
                // actually dismisses already ends the session through the
                // navigator's own pop path.
                //
                // The slot's link is dropped here too: no router ends it on a
                // press that claims nothing through it, and this dialog's own
                // claim means the root never sees an unclaimed press to blur.
                // The release strands the link by epoch as well, but the raw
                // flag is what the slot's paint and the next dispatch would
                // otherwise carry until then.
                if content_held_session && !down_outside {
                    ctx.publish_ime_state(cleared_ime_state());
                    if body_held_session && let Some(pod) = self.body.as_mut() {
                        pod.set_focused(false);
                    }
                    if trailing_held_session && let Some(pod) = self.title_trailing.as_mut() {
                        pod.set_focused(false);
                    }
                }
                // The barrier swallows a secondary press like every other one —
                // it blocks the page behind it whatever button pressed — but it
                // arms no scrim dismiss from it, so a right-click can never
                // close the dialog. The session bookkeeping above is deliberately
                // *not* button-gated: a `Down` is a blur at the root whatever
                // button carried it.
                if !presses(p) {
                    return EventResult::Handled;
                }
                self.scrim_captured = true;
                self.scrim_down_outside = down_outside;
                ctx.capture_pointer();
                EventResult::Handled
            }
            PointerPhase::Move => {
                if self.scrim_captured {
                    EventResult::Handled
                } else {
                    EventResult::Ignored
                }
            }
            PointerPhase::Up => {
                if !self.scrim_captured {
                    return EventResult::Ignored;
                }
                let released_outside = !self.panel.contains(p.position);
                if self.dismissable
                    && self.scrim_dismissible
                    && self.scrim_down_outside
                    && released_outside
                {
                    self.begin_exit();
                }
                self.scrim_captured = false;
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                // Cancel never touches state — just clear the barrier flag.
                self.scrim_captured = false;
                EventResult::Handled
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let label = self
            .semantics_label
            .clone()
            .or_else(|| self.title_text.clone());
        ctx.push_container(
            Role::Dialog,
            |node| {
                node.set_modal();
                if let Some(label) = &label {
                    node.set_label(label.as_str());
                }
            },
            |ctx| {
                if let Some(p) = &self.title {
                    p.semantics_child(ctx);
                }
                if let Some(p) = &self.title_trailing {
                    p.semantics_child(ctx);
                }
                if let Some(p) = &self.body {
                    p.semantics_child(ctx);
                }
                for pod in &self.actions {
                    pod.semantics_child(ctx);
                }
            },
        );
    }

    frust::authoring::visit_children!(title, title_trailing, body, actions);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ProbeHits, probe, pump_frames};
    use frust::NavigatorView;
    use frust::authoring::text::TextContext;
    use frust::authoring::{
        BuildCtx, KeyEvent, Modifiers, PointerButton, PointerEvent, WindowEdgeInsets, WindowInsets,
        any as core_any,
    };
    use frust::authoring::{EditingState, ImeState, KeyboardType};
    use frust::text_input;
    use frust_core::RenderRoot;
    use frust_widgets::navigator;
    use std::any::Any;
    use std::cell::Cell;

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

    /// The same event on the secondary (right) button.
    fn secondary_ev(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: Point::new(x, y),
            button: PointerButton::Secondary,
        })
    }

    fn escape_event() -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn build<S: 'static>(view: &GlyphDialogView<S>) -> GlyphDialogWidget {
        let mut counter = 0u64;
        View::<S>::build(view, &mut BuildCtx::new(&mut counter))
    }

    /// Records fills, rounded fills, shadows, strokes, and transform push/pops.
    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        rrects: Vec<(Point, Size, f64, Color)>,
        shadows: usize,
        strokes: Vec<Color>,
        transforms: Vec<Affine>,
        transform_pops: u32,
    }
    impl PaintScene for Recorder {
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
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, brush: &Brush) {
            if let Brush::Solid(c) = brush {
                self.strokes.push(*c);
            }
        }
        fn push_transform(&mut self, t: Affine) {
            self.transforms.push(t);
        }
        fn pop_transform(&mut self) {
            self.transform_pops += 1;
        }
    }

    // -- Enter/exit staging (advance table) -----------------------------

    #[test]
    fn enter_staging_scales_panel_094_to_1_and_fades_scrim_in() {
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi");
        let mut w = build(&view);
        let (enter, exit) = resolve_timings(None);

        // Seed the clock: panel starts at 0.94, scrim invisible.
        let (scale0, scrim0, animating0) = w.advance(ft_ms(0.0), enter, exit);
        assert!((scale0 - ENTER_SCALE_START).abs() < 1e-6);
        assert!(scrim0.abs() < 1e-6);
        assert!(animating0);
        assert_eq!(w.phase, Phase::Enter);

        // Past the 220ms enter: settles fully shown (scale 1.0, scrim 1.0).
        let (scale1, scrim1, animating1) = w.advance(ft_ms(400.0), enter, exit);
        assert!((scale1 - 1.0).abs() < 1e-6);
        assert!((scrim1 - 1.0).abs() < 1e-6);
        assert!(!animating1);
        assert_eq!(w.phase, Phase::Shown);
    }

    #[test]
    fn exit_is_faster_than_enter_and_reverses_the_staging() {
        // The exit driver (150ms) settles well before the enter driver (220ms).
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi");
        let mut w = build(&view);
        let (enter, exit) = resolve_timings(None);

        w.advance(ft_ms(0.0), enter, exit);
        w.advance(ft_ms(400.0), enter, exit); // -> Shown
        w.begin_exit();
        assert_eq!(w.phase, Phase::Exit);

        // Seed the exit clock: starts fully shown.
        let (scale_seed, scrim_seed, _) = w.advance(ft_ms(400.0), enter, exit);
        assert!((scale_seed - 1.0).abs() < 1e-6);
        assert!((scrim_seed - 1.0).abs() < 1e-6);

        // Still exiting 149ms in (would already be done at the 150ms exit, but
        // not yet at the 220ms enter — proving the exit is the faster driver).
        let (_, _, animating_mid) = w.advance(ft_ms(400.0 + 149.0), enter, exit);
        assert!(animating_mid);

        // Past the 150ms exit: collapsed and Dismissed.
        let (scale_end, scrim_end, animating_end) = w.advance(ft_ms(400.0 + 200.0), enter, exit);
        assert!((scale_end - ENTER_SCALE_START).abs() < 1e-6);
        assert!(scrim_end.abs() < 1e-6);
        assert!(!animating_end);
        assert_eq!(w.phase, Phase::Dismissed);
    }

    #[test]
    fn on_close_fires_once_when_the_exit_completes() {
        let count = Rc::new(Cell::new(0u32));
        let c = count.clone();
        let view: GlyphDialogView<()> = glyph_dialog()
            .title("Hi")
            .on_close(move || c.set(c.get() + 1));
        let mut w = build(&view);
        let (enter, exit) = resolve_timings(None);

        w.advance(ft_ms(0.0), enter, exit);
        w.advance(ft_ms(400.0), enter, exit);
        w.begin_exit();
        w.advance(ft_ms(400.0), enter, exit);
        assert_eq!(count.get(), 0, "on_close waits for the exit to finish");
        w.advance(ft_ms(700.0), enter, exit); // completes the exit
        assert_eq!(count.get(), 1);
        // Idempotent past Dismissed.
        w.advance(ft_ms(900.0), enter, exit);
        assert_eq!(count.get(), 1);
    }

    // -- Close during enter -------------------------------------------------

    const STAGE_AREA: Size = Size::new(400.0, 600.0);

    fn laid_dialog(view: &GlyphDialogView<()>) -> GlyphDialogWidget {
        let mut w = build(view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(STAGE_AREA));
        w
    }

    fn paint_at(w: &mut GlyphDialogWidget, ms: f64) -> Recorder {
        let mut rec = Recorder::default();
        w.paint(
            &mut PaintCtx::for_test(Point::ZERO, STAGE_AREA, ft_ms(ms)),
            &mut rec,
        );
        rec
    }

    #[test]
    fn a_close_mid_enter_exits_from_the_enter_progress_without_a_jump() {
        // A quarter in (progress about 0.73) and two thirds in (the spring
        // curve's overshoot, about 1.04).
        for close_ms in [55.0, 147.0] {
            let mut w = laid_dialog(&glyph_dialog().title("Hi"));
            paint_at(&mut w, 0.0);
            let enter = paint_at(&mut w, close_ms);
            assert_eq!(w.phase, Phase::Enter, "mid-enter at {close_ms} ms");
            w.begin_exit();
            let exit = paint_at(&mut w, close_ms + 16.0);
            let (a, b) = (
                enter.transforms[0].as_coeffs(),
                exit.transforms[0].as_coeffs(),
            );
            for (x, y) in a.iter().zip(b.iter()) {
                assert!((x - y).abs() < 1e-9, "{a:?} != {b:?}");
            }
            let scrim = |r: &Recorder| r.rects[0].2.components[3];
            assert!((scrim(&enter) - scrim(&exit)).abs() < 1e-6, "same scrim");

            let mut prev = b[0];
            let mut ms = close_ms + 16.0;
            while w.phase == Phase::Exit {
                ms += 16.0;
                let scale = paint_at(&mut w, ms).transforms[0].as_coeffs()[0];
                assert!(scale < prev, "the exit shrinks every frame");
                prev = scale;
            }
            assert_eq!(w.phase, Phase::Dismissed);
            assert!((prev - ENTER_SCALE_START).abs() < 1e-9);
        }
    }

    #[test]
    fn a_close_before_the_first_paint_draws_nothing_and_closes_once() {
        let closes = Rc::new(Cell::new(0u32));
        let counter = closes.clone();
        let signal = Rc::new(Cell::new(0u64));
        let mut view: GlyphDialogView<()> = glyph_dialog()
            .title("Hi")
            .on_close(move || counter.set(counter.get() + 1));
        view.dismiss_signal = Some(signal.clone());
        let mut w = laid_dialog(&view);
        signal.set(1);
        for ms in [0.0, 16.0, 500.0] {
            let rec = paint_at(&mut w, ms);
            assert!(
                rec.rects.is_empty() && rec.rrects.is_empty(),
                "no scrim, no panel"
            );
            assert!(rec.transforms.is_empty());
            assert_eq!(w.phase, Phase::Dismissed);
            assert_eq!(closes.get(), 1);
        }
    }

    #[test]
    fn scrim_uses_own_fade_while_panel_scales_under_a_transform() {
        // Paint at enter start: the scrim fill is emitted *before* the transform
        // push (its own fade), and the panel fill/border ride inside the
        // transform — so scrim and panel stage independently.
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi");
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let area = Size::new(400.0, 600.0);
        w.layout(&mut lctx, &BoxConstraints::tight(area));

        let mut rec = Recorder::default();
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        w.paint(&mut pctx, &mut rec);

        // A full-area scrim fill, at (near) zero alpha at the seeded start.
        assert_eq!(rec.rects[0].1, area);
        assert!(
            rec.rects[0].2.components[3] < 1e-3,
            "scrim starts transparent"
        );
        // Panel fill + border stroke + shadow emitted under one transform.
        assert_eq!(rec.transforms.len(), 1);
        assert_eq!(rec.transform_pops, 1);
        assert_eq!(rec.rrects.len(), 1, "the panel surface fill");
        assert_eq!(rec.strokes.len(), 1, "the panel border stroke");
        assert_eq!(rec.shadows, 1, "the chrome-level shadow");
        assert!(
            pctx.needs_frame(),
            "an in-flight enter requests another frame"
        );
    }

    // -- Token assertions (dark + light) --------------------------------

    #[test]
    fn glyph_dark_and_light_resolve_panel_ring_and_scrim() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(frust::Brightness::Light);
        for theme in [&dark, &light] {
            assert_eq!(
                resolve_container(Some(theme)),
                theme.scheme().surface_container_high
            );
            assert_eq!(resolve_border(Some(theme)), theme.scheme().outline);
            assert_eq!(resolve_scrim(Some(theme)), theme.scheme().scrim);
            assert_eq!(resolve_radius(Some(theme)), theme.shape.large);
        }
        // Dark and light panels differ (not a mere value flip).
        assert_ne!(
            resolve_container(Some(&dark)),
            resolve_container(Some(&light))
        );
    }

    #[test]
    fn themed_paint_fills_panel_with_glyph_surface() {
        let theme = crate::baseline();
        let view: GlyphDialogView<()> = glyph_dialog().title("Confirm");
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let area = Size::new(400.0, 600.0);
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(&theme as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));

        let mut rec = Recorder::default();
        // Advance to Shown so the panel is at full opacity/scale.
        let mut pctx = PaintCtx::new(Point::ZERO, area).with_theme(&theme);
        w.phase = Phase::Shown;
        w.paint(&mut pctx, &mut rec);
        assert_eq!(rec.rrects[0].3, theme.scheme().surface_container_high);
        assert_eq!(rec.rrects[0].2, theme.shape.large);
        assert_eq!(rec.strokes[0], theme.scheme().outline);
    }

    // -- Navigator integration: scrim cancel pops with an empty result --

    #[derive(Default)]
    struct NavState {
        results: Vec<Option<bool>>,
        /// Pop results delivered to a second dialog pushed over the first.
        covering_results: usize,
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
    fn scrim_cancel_animates_then_pops_dialog_with_empty_result() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_glyph_dialog(
            &controller,
            || glyph_dialog().title("Confirm"),
            |state: &mut NavState, result: PopResult| {
                state.results.push(result.take::<bool>());
            },
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        // Settle the enter animation.
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        // Tap the scrim (top-left, outside the centered panel).
        root.event(&mut state, &ev(PointerPhase::Down, 5.0, 5.0));
        root.event(&mut state, &ev(PointerPhase::Up, 5.0, 5.0));
        assert!(
            state.results.is_empty(),
            "the exit animation has not finished yet"
        );

        // Drive the exit to completion: on_close (controller.pop()) fires, then
        // the next rebuild applies the pop and the result callback flushes.
        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 5.0));

        assert_eq!(
            state.results,
            vec![None],
            "scrim cancel pops with an empty result"
        );
    }

    #[test]
    fn non_dismissible_scrim_does_not_cancel() {
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi").scrim_dismissible(false);
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(Size::new(400.0, 600.0)));

        let mut dummy = ();
        let dispatch = |w: &mut GlyphDialogWidget, dummy: &mut (), e: &InputEvent| {
            let s: &mut dyn Any = dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, Size::new(400.0, 600.0));
            w.event(&mut ctx, e)
        };
        dispatch(&mut w, &mut dummy, &ev(PointerPhase::Down, 5.0, 5.0));
        dispatch(&mut w, &mut dummy, &ev(PointerPhase::Up, 5.0, 5.0));
        assert_eq!(
            w.phase,
            Phase::Enter,
            "a non-dismissible scrim never begins exit"
        );
    }

    #[test]
    fn a_secondary_scrim_press_is_swallowed_but_never_dismisses() {
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi");
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(Size::new(400.0, 600.0)));

        let mut dummy = ();
        let dispatch = |w: &mut GlyphDialogWidget, dummy: &mut (), e: &InputEvent| {
            let s: &mut dyn Any = dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, Size::new(400.0, 600.0));
            w.event(&mut ctx, e)
        };
        // The same top-left scrim point a primary tap dismisses from.
        let r = dispatch(
            &mut w,
            &mut dummy,
            &secondary_ev(PointerPhase::Down, 5.0, 5.0),
        );
        assert_eq!(
            r,
            EventResult::Handled,
            "the barrier still swallows it — the page behind stays blocked"
        );
        assert!(!w.scrim_captured, "but arms no scrim dismiss");
        dispatch(
            &mut w,
            &mut dummy,
            &secondary_ev(PointerPhase::Up, 5.0, 5.0),
        );
        assert_eq!(
            w.phase,
            Phase::Enter,
            "a right-click never begins the dialog's exit"
        );

        // The primary scrim tap still dismisses.
        dispatch(&mut w, &mut dummy, &ev(PointerPhase::Down, 5.0, 5.0));
        dispatch(&mut w, &mut dummy, &ev(PointerPhase::Up, 5.0, 5.0));
        assert_eq!(w.phase, Phase::Exit);
    }

    // -- `dismissable(bool)` gates the scrim and Escape together --

    #[test]
    fn dismissable_false_gates_scrim_tap() {
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi").dismissable(false);
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(Size::new(400.0, 600.0)));

        let mut dummy = ();
        let dispatch = |w: &mut GlyphDialogWidget, dummy: &mut (), e: &InputEvent| {
            let s: &mut dyn Any = dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, Size::new(400.0, 600.0));
            w.event(&mut ctx, e)
        };
        dispatch(&mut w, &mut dummy, &ev(PointerPhase::Down, 5.0, 5.0));
        dispatch(&mut w, &mut dummy, &ev(PointerPhase::Up, 5.0, 5.0));
        assert_eq!(
            w.phase,
            Phase::Enter,
            "dismissable(false) gates the scrim tap too"
        );
    }

    #[test]
    fn dismissable_false_gates_escape() {
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi").dismissable(false);
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(Size::new(400.0, 600.0)));

        let mut dummy = ();
        let dispatch = |w: &mut GlyphDialogWidget, dummy: &mut (), e: &InputEvent| {
            let s: &mut dyn Any = dummy;
            let mut ctx = EventCtx::new(s, Point::ZERO, Size::new(400.0, 600.0));
            w.event(&mut ctx, e)
        };
        // A press claims focus (as usual), but the subsequent Escape is gated.
        dispatch(&mut w, &mut dummy, &ev(PointerPhase::Down, 5.0, 5.0));
        dispatch(&mut w, &mut dummy, &ev(PointerPhase::Up, 5.0, 5.0));
        dispatch(&mut w, &mut dummy, &escape_event());
        assert_eq!(w.phase, Phase::Enter, "dismissable(false) gates Escape");
    }

    // -- back request routes through dismissable/BackPolicy --

    #[test]
    fn back_request_dismissable_true_animates_exit_then_pops() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_glyph_dialog(
            &controller,
            || glyph_dialog().title("Confirm"),
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0)); // settled: Shown

        assert!(
            controller.back_interest(),
            "a dismissable dialog claims back interest"
        );

        controller.request_back();
        root.rebuild(&mut app, &mut state);
        assert_eq!(
            controller.depth(),
            2,
            "DismissAnimated: the stack is unchanged immediately"
        );

        // The next paint observes the bumped signal and begins the exit; drive
        // it to completion the same way a scrim cancel does.
        root.paint(&mut Recorder::default(), ft_ms(400.0));
        assert!(
            state.results.is_empty(),
            "the exit animation has not finished yet"
        );
        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 5.0));

        assert_eq!(
            state.results,
            vec![None],
            "a back request animates the exit then pops"
        );
        assert_eq!(controller.depth(), 1);
    }

    #[test]
    fn back_request_dismissable_false_vetoes_stack_unchanged() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_glyph_dialog(
            &controller,
            || glyph_dialog().title("Confirm").dismissable(false),
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0)); // settled: Shown

        assert!(
            controller.back_interest(),
            "a Veto (non-dismissable) dialog still claims back interest"
        );

        controller.request_back();
        root.rebuild(&mut app, &mut state);
        assert_eq!(controller.depth(), 2, "Veto leaves the stack unchanged");

        // No staging began: driving further frames still never pops.
        root.paint(&mut Recorder::default(), ft_ms(450.0));
        root.paint(&mut Recorder::default(), ft_ms(900.0));
        assert!(
            state.results.is_empty(),
            "a non-dismissable dialog never pops on a back request"
        );
        assert_eq!(controller.depth(), 2);
    }

    #[test]
    fn escape_begins_exit_after_a_press_claims_focus() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_glyph_dialog(
            &controller,
            || glyph_dialog().title("Confirm"),
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        // A press claims focus; Escape then begins the exit and eventually pops.
        let (cx, cy) = (area.width / 2.0, area.height / 2.0);
        root.event(&mut state, &ev(PointerPhase::Down, cx, cy));
        root.event(&mut state, &ev(PointerPhase::Up, cx, cy));
        root.event(&mut state, &escape_event());
        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 5.0));

        assert_eq!(
            state.results,
            vec![None],
            "Escape dismisses the focused dialog"
        );
    }

    #[test]
    fn a_down_reclaims_focus_after_an_external_blur() {
        use frust::authoring::ChildPod;

        let view: GlyphDialogView<()> = glyph_dialog().title("Hi");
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
             keeps the root's focus/IME session alive while the dialog is up"
        );
    }

    // -- Focus on appear: no press needed --

    /// A full-page focusable leaf bound to `handle`: the control a dialog is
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
            self.root
                .event(&mut self.state, &ev(PointerPhase::Down, 5.0, 5.0));
            self.root
                .event(&mut self.state, &ev(PointerPhase::Up, 5.0, 5.0));
            self.settle();
            assert!(self.opener.is_focused(), "the opener holds the session");
        }

        fn show(&mut self) {
            show_glyph_dialog(
                &self.controller,
                || glyph_dialog().title("Confirm"),
                |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
            );
            self.settle();
        }

        /// Show a dialog whose one action is a Tab stop bound to `stop`: a
        /// Close button's stand-in, declining every key as a button declines
        /// Escape.
        fn show_over_a_stop(&mut self, stop: &frust::FocusHandle) {
            let stop = stop.clone();
            show_glyph_dialog(
                &self.controller,
                move || glyph_dialog().title("Confirm").action(Stop(stop.clone())),
                |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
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

    /// A 120x40 Tab stop bound to its handle that declines every event.
    struct Stop(frust::FocusHandle);
    struct StopW(frust::FocusHandle);
    impl View<NavState> for Stop {
        type Element = StopW;
        fn build(&self, _c: &mut BuildCtx<'_>) -> StopW {
            StopW(self.0.clone())
        }
        fn rebuild(&self, _p: &Self, _e: &mut StopW, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for StopW {
        fn layout(&mut self, _c: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(120.0, 40.0))
        }
        fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
            ctx.bind_focus_handle(&self.0);
        }
        fn is_focusable(&self) -> bool {
            true
        }
    }

    #[test]
    fn escape_dismisses_glyph_dialog_after_tab_focuses_a_control_inside() {
        let mut f = FocusFixture::new();
        let stop = frust::FocusHandle::new();
        f.show_over_a_stop(&stop);
        assert_eq!(f.controller.depth(), 2, "the dialog is up");
        f.tab();
        assert!(stop.is_focused(), "Tab moved the session inside the dialog");
        f.escape();
        assert_eq!(
            f.controller.depth(),
            1,
            "the declined Escape is the dialog's"
        );
        assert_eq!(f.state.results, vec![None]);
    }

    #[test]
    fn escape_dismisses_glyph_dialog_with_no_pointer_interaction() {
        let mut f = FocusFixture::new();
        f.show();
        assert_eq!(f.controller.depth(), 2, "the dialog is up");
        assert!(f.root.is_focus_active(), "the dialog took the session");
        f.escape();
        assert_eq!(f.controller.depth(), 1, "one Escape, no press");
        assert_eq!(f.state.results, vec![None]);

        // A second dialog is a fresh widget, and takes the session again.
        f.show();
        f.escape();
        assert_eq!(f.state.results, vec![None, None]);
    }

    #[test]
    fn focus_returns_to_the_opener_when_glyph_dialog_closes() {
        let mut f = FocusFixture::new();
        f.focus_the_opener();
        f.show();
        assert!(!f.opener.is_focused(), "the dialog took the session");
        f.escape();
        assert_eq!(f.controller.depth(), 1);
        assert!(f.opener.is_focused(), "and handed it back as it left");
    }

    #[test]
    fn action_pops_with_a_value_via_navigator() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        let action_w = 80.0;
        let action_h = 36.0;
        {
            let confirm = controller.clone();
            controller.push_transparent_for_result(
                move || {
                    let c = confirm.clone();
                    core_any::<NavState, _>(glyph_dialog().action(tap_action(
                        action_w,
                        action_h,
                        move |_s: &mut NavState| c.pop_with_result(PopResult::of(true)),
                    )))
                },
                TransitionSpec::NONE,
                |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
            );
        }
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        // With no title/body the panel is MIN_WIDTH wide, centered; the action
        // hugs the trailing edge, DIALOG_PADDING from the top.
        let panel_x = (area.width - MIN_WIDTH) / 2.0;
        let panel_h = 2.0 * DIALOG_PADDING + action_h;
        let panel_y = (area.height - panel_h) / 2.0;
        let action_cx = panel_x + MIN_WIDTH - DIALOG_PADDING - action_w / 2.0;
        let action_cy = panel_y + DIALOG_PADDING + action_h / 2.0;

        root.event(&mut state, &ev(PointerPhase::Down, action_cx, action_cy));
        root.event(&mut state, &ev(PointerPhase::Up, action_cx, action_cy));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.event(&mut state, &ev(PointerPhase::Move, 5.0, 5.0));

        assert_eq!(state.results, vec![Some(true)], "the action pops with true");
    }

    // -- Suppressing-container contract: no dangling capture after dismiss --

    #[test]
    fn no_dangling_capture_after_dismiss() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(400.0, 600.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        show_glyph_dialog(
            &controller,
            || glyph_dialog().title("Confirm"),
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        // Press+release on the scrim: the modal barrier captured the pointer and
        // begins the exit. Drive it to completion and pop.
        root.event(&mut state, &ev(PointerPhase::Down, 5.0, 5.0));
        root.event(&mut state, &ev(PointerPhase::Up, 5.0, 5.0));
        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        // The dialog page is gone; the underlying page now receives events. A
        // stray Up must not be routed into a torn-down dialog's captured barrier.
        assert!(
            !root.is_pointer_captured(),
            "no capture survives the dismiss"
        );
        root.event(&mut state, &ev(PointerPhase::Up, 5.0, 5.0));
        assert_eq!(state.results, vec![None]);
    }

    #[test]
    fn semantics_is_a_modal_dialog_labelled_by_title() {
        fn logic(_s: &mut ()) -> GlyphDialogView<()> {
            glyph_dialog().title("Confirm").body("Sure?")
        }
        let mut root: RenderRoot<(), GlyphDialogView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Dialog)
            .expect("a Role::Dialog node is contributed");
        assert!(node.is_modal(), "the dialog node sets the modal flag");
        assert_eq!(node.label(), Some("Confirm"));
        assert!(
            !node.children().is_empty(),
            "title/body are semantics children"
        );
    }

    // -- `.content()`: an arbitrary body/content-slot view -------------

    #[test]
    fn body_only_dialog_still_builds_a_text_child_and_records_body_text() {
        // Regression guard: with no `.content()`, `body_slot()` must still
        // resolve exactly like the pre-`.content()` `Option<String>` path.
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi").body("Sure?");
        let w = build(&view);
        assert!(w.body.is_some(), "body text still builds a child pod");
        assert_eq!(w.body_text.as_deref(), Some("Sure?"));
    }

    #[test]
    fn content_wins_over_body_when_both_are_set() {
        let view: GlyphDialogView<()> = glyph_dialog()
            .title("Both")
            .body("ignored text")
            .content(tap_action(50.0, 20.0, |_s: &mut ()| {}));
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(Size::new(400.0, 600.0)));

        assert_eq!(
            w.body_text, None,
            "content wins: the body text is not the active slot"
        );
        let slot_size = w.body.as_ref().expect("slot built").size();
        assert_eq!(
            slot_size,
            Size::new(50.0, 20.0),
            "the slot holds the fixed-size content view, not laid-out body text"
        );
    }

    #[test]
    fn content_taller_than_viewport_is_not_clamped_or_scrolled() {
        // The documented overflow limit (see the module docs' "Body/content
        // slot" section): the slot gets loose width / unbounded height, and
        // an oversized content view is neither clipped nor auto-scrolled.
        let view: GlyphDialogView<()> =
            glyph_dialog()
                .title("Tall")
                .content(tap_action(300.0, 2000.0, |_s: &mut ()| {}));
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let area = Size::new(400.0, 600.0);
        w.layout(&mut lctx, &BoxConstraints::tight(area));

        let content_size = w.body.as_ref().expect("content pod built").size();
        assert_eq!(
            content_size.height, 2000.0,
            "the content slot gets unbounded (loose) height, matching body's own sizing"
        );
        assert!(
            w.panel.height() > area.height,
            "an oversized content slot is not clipped or scrolled — the panel simply grows \
             past the viewport; wrap unbounded content in your own scroll view instead"
        );
    }

    #[test]
    fn content_text_field_takes_focus_and_accepts_typing() {
        // The motivating case: a text field inside `.content()` must actually
        // be reachable — a focused child must receive keystrokes before the
        // dialog's own Escape/dismiss handling gets a look at them.
        #[derive(Default)]
        struct FieldState {
            text: String,
        }

        let view: GlyphDialogView<FieldState> = glyph_dialog().title("Rename").content(core_any::<
            FieldState,
            _,
        >(
            text_input(String::new(), |s: &mut FieldState, v| {
                s.text = v;
            }),
        ));
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let area = Size::new(400.0, 600.0);
        w.layout(&mut lctx, &BoxConstraints::tight(area));

        let content_pod = w.body.as_ref().expect("content pod is built");
        let tap = Point::new(
            content_pod.origin().x + content_pod.size().width / 2.0,
            content_pod.origin().y + content_pod.size().height / 2.0,
        );

        let mut state = FieldState::default();
        let dispatch = |w: &mut GlyphDialogWidget, state: &mut FieldState, e: &InputEvent| {
            let s: &mut dyn Any = state;
            let mut ctx = EventCtx::new(s, Point::ZERO, area);
            w.event(&mut ctx, e)
        };

        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, tap.x, tap.y));
        assert!(
            w.body.as_ref().unwrap().is_focused(),
            "tapping the content field focuses it (not swallowed by the scrim barrier)"
        );
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, tap.x, tap.y));

        dispatch(
            &mut w,
            &mut state,
            &InputEvent::Key(KeyEvent {
                key: Key::Character("a".to_string()),
                modifiers: Modifiers::default(),
                repeat: false,
            }),
        );
        assert_eq!(
            state.text, "a",
            "the focused content field received the keystroke instead of it being \
             swallowed by the dialog's own Key handling"
        );
    }

    // -- Screen margin on narrow windows ---------------------------------

    #[test]
    fn narrow_window_keeps_a_screen_margin_on_both_sides_even_with_stretching_content() {
        // A `CrossAxisAlignment::Stretch`-style content view that always wants
        // the full available width — bc.constrain clamps it down to
        // content_max_w, so this exercises the same path a stretched field
        // column would.
        let view: GlyphDialogView<()> =
            glyph_dialog()
                .title("Hi")
                .content(tap_action(10_000.0, 20.0, |_s: &mut ()| {}));
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let area = Size::new(393.0, 800.0);
        w.layout(&mut lctx, &BoxConstraints::tight(area));

        assert_eq!(w.panel.width(), area.width - 2.0 * SCREEN_MARGIN);
        assert_eq!(w.panel.x0, SCREEN_MARGIN, "margin on the leading edge");
        assert_eq!(
            area.width - (w.panel.x0 + w.panel.width()),
            SCREEN_MARGIN,
            "margin on the trailing edge"
        );
    }

    #[test]
    fn window_narrower_than_min_width_plus_margins_still_gets_the_margin() {
        // 320 is narrower than MIN_WIDTH (300) + 2 * SCREEN_MARGIN (48) — the
        // margin must win over MIN_WIDTH's own floor rather than inverting the
        // lower/upper clamp back out to full bleed.
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi");
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let area = Size::new(320.0, 600.0);
        w.layout(&mut lctx, &BoxConstraints::tight(area));

        assert_eq!(w.panel.width(), 272.0);
        assert_eq!(w.panel.x0, SCREEN_MARGIN);
    }

    #[test]
    fn pathologically_tiny_window_does_not_panic_and_stays_non_negative() {
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi");
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let area = Size::new(30.0, 60.0);
        w.layout(&mut lctx, &BoxConstraints::tight(area));

        assert!(w.panel.width() >= 0.0);
        assert!(w.panel.x0 >= 0.0);
    }

    #[test]
    fn wide_window_still_caps_at_max_width_unaffected_by_the_margin() {
        // area_w (600) exceeds MAX_WIDTH + 2 * SCREEN_MARGIN (528): the panel
        // caps at MAX_WIDTH exactly as it did before the margin was added.
        let view: GlyphDialogView<()> =
            glyph_dialog()
                .title("Hi")
                .content(tap_action(10_000.0, 20.0, |_s: &mut ()| {}));
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let area = Size::new(600.0, 800.0);
        w.layout(&mut lctx, &BoxConstraints::tight(area));

        assert_eq!(w.panel.width(), MAX_WIDTH);
        assert_eq!(w.panel.x0, (area.width - MAX_WIDTH) / 2.0);
    }

    // -- Width cap override ----------------------------------------------

    /// A dialog whose content takes all the width it is offered.
    fn filling_dialog() -> GlyphDialogView<()> {
        glyph_dialog()
            .title("Hi")
            .content(tap_action(10_000.0, 20.0, |_s: &mut ()| {}))
    }

    /// The panel's `(x0, width)` in an area of `area_w`.
    fn panel_span(w: &mut GlyphDialogWidget, area_w: f64) -> (f64, f64) {
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(Size::new(area_w, 800.0)));
        (w.panel.x0, w.panel.width())
    }

    #[test]
    fn max_width_replaces_the_cap_and_keeps_the_screen_margin() {
        let view = filling_dialog().max_width(720.0);
        let mut w = build(&view);
        assert_eq!(panel_span(&mut w, 1000.0), (140.0, 720.0));
        assert_eq!(
            panel_span(&mut w, 500.0),
            (SCREEN_MARGIN, 500.0 - 2.0 * SCREEN_MARGIN)
        );
    }

    #[test]
    fn a_max_width_below_min_width_still_caps_the_panel() {
        let view = filling_dialog().max_width(200.0);
        assert_eq!(panel_span(&mut build(&view), 1000.0), (400.0, 200.0));
    }

    #[test]
    fn an_unusable_max_width_means_the_default() {
        for cap in [0.0, -120.0, f64::NAN, f64::INFINITY] {
            let view = filling_dialog().max_width(720.0).max_width(cap);
            let (_, width) = panel_span(&mut build(&view), 1000.0);
            assert_eq!(width, MAX_WIDTH, "cap {cap}");
        }
        let view = filling_dialog().max_width(720.0).max_width(None);
        assert_eq!(panel_span(&mut build(&view), 1000.0).1, MAX_WIDTH);
    }

    #[test]
    fn rebuild_relayouts_on_a_max_width_change() {
        let plain: GlyphDialogView<()> = glyph_dialog().title("Hi");
        let wide: GlyphDialogView<()> = glyph_dialog().title("Hi").max_width(720.0);
        let mut w = build(&plain);
        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&wide, &plain, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(flags.contains(ChangeFlags::LAYOUT | ChangeFlags::PAINT));
        assert_eq!(w.max_width, Some(720.0));
    }

    // -- Keyboard avoidance: the panel centers in the free band ----------

    /// The retained dialog at the root of `root`'s tree (mirrors
    /// `safe_area`'s `safe_area_widget` helper).
    fn dialog_widget<S: 'static>(root: &RenderRoot<S, GlyphDialogView<S>>) -> &GlyphDialogWidget {
        let id = root.root_id().expect("root built");
        (root.tree().pod(id).expect("root pod").widget() as &dyn Any)
            .downcast_ref::<GlyphDialogWidget>()
            .expect("the root is a GlyphDialogWidget")
    }

    /// A keyboard-only inset push: `view_insets.bottom` (never `view_padding` —
    /// system bars are not the IME, see `frust_core::WindowInsets`).
    fn ime_insets(bottom: f64) -> WindowInsets {
        WindowInsets::new(
            WindowEdgeInsets::ZERO,
            WindowEdgeInsets::new(0.0, 0.0, 0.0, bottom),
        )
    }

    /// Title + a fixed-size action: `20 + 20 (title) + 20 (gap) + 36 + 20`.
    const TITLED_ACTION_PANEL_H: f64 = 116.0;

    fn titled_action_dialog(_s: &mut ()) -> GlyphDialogView<()> {
        glyph_dialog()
            .title("Confirm")
            .action(tap_action(80.0, 36.0, |_s: &mut ()| {}))
    }

    #[test]
    fn keyboard_inset_centers_the_panel_in_the_free_area() {
        // A short display (iPhone-SE-class) with a 300px keyboard up: centering
        // in the FULL window would push the action row under the keyboard,
        // which is exactly the device report this pins.
        let area = Size::new(375.0, 667.0);
        let ime = 300.0;
        let free_bottom = area.height - ime;

        let mut root: RenderRoot<(), GlyphDialogView<()>> = RenderRoot::new();
        let mut state = ();
        let mut tcx = TextContext::new();
        root.rebuild(&mut titled_action_dialog, &mut state);
        root.set_insets(ime_insets(ime));
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        let w = dialog_widget(&root);
        assert_eq!(w.panel.height(), TITLED_ACTION_PANEL_H);
        assert_eq!(
            w.panel.y0,
            (free_bottom - TITLED_ACTION_PANEL_H) / 2.0,
            "the panel centers in the keyboard-free band, not the window"
        );
        assert!(
            w.panel.y1 <= free_bottom,
            "the whole panel clears the keyboard ({} vs {free_bottom})",
            w.panel.y1
        );
        // The action row — the button the device report could not reach — sits
        // above the keyboard line, unlike the pre-fix centered position.
        let action = w.actions.first().expect("one action");
        assert!(
            action.origin().y + action.size().height <= free_bottom,
            "the action row is visible above the keyboard"
        );
        assert!(
            (area.height - TITLED_ACTION_PANEL_H) / 2.0 + TITLED_ACTION_PANEL_H > free_bottom,
            "sanity: the old full-window centering really did overlap the keyboard"
        );
    }

    #[test]
    fn keyboard_retraction_recenters_the_panel() {
        // Same input, reverse direction: insets are a layout input, so dropping
        // them back to zero re-centers the panel with no widget-side state.
        let area = Size::new(375.0, 667.0);
        let mut root: RenderRoot<(), GlyphDialogView<()>> = RenderRoot::new();
        let mut state = ();
        let mut tcx = TextContext::new();
        root.rebuild(&mut titled_action_dialog, &mut state);

        root.set_insets(ime_insets(300.0));
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        let raised_y = dialog_widget(&root).panel.y0;

        root.set_insets(WindowInsets::default());
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        let settled_y = dialog_widget(&root).panel.y0;

        assert_eq!(
            settled_y,
            (area.height - TITLED_ACTION_PANEL_H) / 2.0,
            "with the keyboard gone the band is the window again"
        );
        assert!(settled_y > raised_y, "the panel moved back down");
    }

    #[test]
    fn panel_taller_than_the_free_area_pins_to_the_top() {
        // The documented degrade: the panel's own height is never clamped to
        // the band (no clipping, no auto-scrolling), so an oversized panel pins
        // to the top and overflows downward rather than sliding off the top.
        fn logic(_s: &mut ()) -> GlyphDialogView<()> {
            glyph_dialog()
                .title("Tall")
                .content(tap_action(200.0, 500.0, |_s: &mut ()| {}))
        }
        let mut root: RenderRoot<(), GlyphDialogView<()>> = RenderRoot::new();
        let mut state = ();
        let mut tcx = TextContext::new();
        root.rebuild(&mut logic, &mut state);
        root.set_insets(ime_insets(400.0));
        root.layout_with_text(Size::new(375.0, 667.0), &mut tcx as &mut dyn Any);

        let w = dialog_widget(&root);
        assert_eq!(w.panel.y0, 0.0, "pinned to the top, never negative");
        assert!(
            w.panel.height() > 667.0 - 400.0,
            "sanity: taller than the band"
        );
    }

    #[test]
    fn keyboard_inset_leaves_the_screen_margin_and_max_width_alone() {
        // The full-bleed fix (`SCREEN_MARGIN`) is untouched by the vertical
        // band: a narrow window with a keyboard up still gets its per-side
        // margin, and the panel width is unchanged by the inset.
        fn logic(_s: &mut ()) -> GlyphDialogView<()> {
            glyph_dialog()
                .title("Hi")
                .content(tap_action(10_000.0, 20.0, |_s: &mut ()| {}))
        }
        let area = Size::new(393.0, 800.0);
        let mut root: RenderRoot<(), GlyphDialogView<()>> = RenderRoot::new();
        let mut state = ();
        let mut tcx = TextContext::new();
        root.rebuild(&mut logic, &mut state);
        root.set_insets(ime_insets(336.0));
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        let w = dialog_widget(&root);
        assert_eq!(w.panel.width(), area.width - 2.0 * SCREEN_MARGIN);
        assert_eq!(w.panel.x0, SCREEN_MARGIN);
        assert!(
            w.panel.y1 <= area.height - 336.0,
            "still clears the keyboard"
        );
    }

    // -- Dead-space blur: the field's session ends, the dialog does not --

    #[derive(Default)]
    struct FieldState {
        text: String,
        /// The content is a plain text run instead of the field: flipping it
        /// tears the field down on the next rebuild.
        field_gone: bool,
        /// The field sits in the title's trailing slot instead of the content.
        in_title: bool,
    }

    fn field_dialog(s: &mut FieldState) -> GlyphDialogView<FieldState> {
        let field = if s.field_gone {
            core_any::<FieldState, _>(text("Saved"))
        } else {
            core_any::<FieldState, _>(text_input(s.text.clone(), |s: &mut FieldState, v| {
                s.text = v
            }))
        };
        let base = glyph_dialog().title("New token").action(tap_action(
            80.0,
            36.0,
            |_s: &mut FieldState| {},
        ));
        if s.in_title {
            base.title_trailing(field)
        } else {
            base.content(field)
        }
    }

    /// The pod holding the field: the content, or the title's trailing slot.
    fn field_pod(w: &GlyphDialogWidget, in_title: bool) -> &ChildPod {
        let pod = if in_title {
            w.title_trailing.as_ref()
        } else {
            w.body.as_ref()
        };
        pod.expect("the field is built")
    }

    /// A mounted dialog whose content field holds the live focus/IME session,
    /// plus the geometry the blur tests aim at.
    struct FieldFixture {
        root: RenderRoot<FieldState, GlyphDialogView<FieldState>>,
        state: FieldState,
        /// Dead panel space: inside the panel's padding, on no child.
        dead: Point,
        /// The center of the action button.
        action: Point,
    }

    fn focused_field_dialog(area: Size) -> FieldFixture {
        focused_field_dialog_in(area, false)
    }

    /// [`focused_field_dialog`] with the field in the title's trailing slot
    /// when `in_title`.
    fn focused_field_dialog_in(area: Size, in_title: bool) -> FieldFixture {
        let mut root: RenderRoot<FieldState, GlyphDialogView<FieldState>> = RenderRoot::new();
        let mut state = FieldState {
            in_title,
            ..FieldState::default()
        };
        let mut tcx = TextContext::new();
        root.rebuild(&mut field_dialog, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0)); // settled: Shown
        // The frame the dialog's focus-on-appear request asked for: the
        // rebuild grants it, so the dialog holds the session before the tap.
        root.rebuild(&mut field_dialog, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(416.0));
        assert!(root.is_focus_active(), "the dialog took the session");

        let (field, dead, action) = {
            let w = dialog_widget(&root);
            let f = field_pod(w, in_title);
            let a = w.actions.first().expect("one action");
            (
                Point::new(
                    f.origin().x + f.size().width / 2.0,
                    f.origin().y + f.size().height / 2.0,
                ),
                // Inside the panel, inside DIALOG_PADDING: no child lives here.
                Point::new(w.panel.x0 + 2.0, w.panel.y0 + 2.0),
                Point::new(
                    a.origin().x + a.size().width / 2.0,
                    a.origin().y + a.size().height / 2.0,
                ),
            )
        };

        // Focus the field: a Down claims, and the field publishes its surface.
        root.event(&mut state, &ev(PointerPhase::Down, field.x, field.y));
        root.event(&mut state, &ev(PointerPhase::Up, field.x, field.y));
        assert!(
            root.ime_state().is_some(),
            "precondition: the field owns a live IME session"
        );
        assert!(root.is_focus_active());

        FieldFixture {
            root,
            state,
            dead,
            action,
        }
    }

    #[test]
    fn dead_space_down_ends_the_field_session_and_keeps_the_dialog_open() {
        let area = Size::new(375.0, 667.0);
        let mut f = focused_field_dialog(area);

        f.root
            .event(&mut f.state, &ev(PointerPhase::Down, f.dead.x, f.dead.y));

        assert!(
            f.root.ime_state().is_none(),
            "a Down on dead panel space ends the field's IME session — the keyboard retracts"
        );
        let w = dialog_widget(&f.root);
        assert!(
            !w.body.as_ref().expect("field").is_focused(),
            "the field lost the recorded focus path (it blurred)"
        );
        assert_ne!(w.phase, Phase::Exit, "the dialog is not dismissing");
        assert_ne!(w.phase, Phase::Dismissed);

        // ...and it stays cleared: the blurred field must not republish its
        // surface on the next painted frame.
        f.root
            .event(&mut f.state, &ev(PointerPhase::Up, f.dead.x, f.dead.y));
        f.root.paint(&mut Recorder::default(), ft_ms(500.0));
        assert!(
            f.root.ime_state().is_none(),
            "no resurrection on the next paint"
        );
        assert_eq!(
            dialog_widget(&f.root).phase,
            Phase::Shown,
            "the dialog is still open after the blur"
        );
    }

    #[test]
    fn dead_space_down_ends_a_title_trailing_field_session_the_same_way() {
        let area = Size::new(375.0, 667.0);
        let mut f = focused_field_dialog_in(area, true);
        assert!(
            field_pod(dialog_widget(&f.root), true).holds_live_focus(),
            "precondition: the title-trailing field holds the session"
        );

        f.root
            .event(&mut f.state, &ev(PointerPhase::Down, f.dead.x, f.dead.y));

        assert!(
            f.root.ime_state().is_none(),
            "a Down on dead panel space ends the title field's IME session too"
        );
        let w = dialog_widget(&f.root);
        assert!(
            !field_pod(w, true).is_focused(),
            "the title-trailing field lost the recorded focus path (it blurred)"
        );
        assert_ne!(w.phase, Phase::Exit, "the dialog is not dismissing");

        f.root
            .event(&mut f.state, &ev(PointerPhase::Up, f.dead.x, f.dead.y));
        f.root.paint(&mut Recorder::default(), ft_ms(500.0));
        assert!(
            f.root.ime_state().is_none(),
            "no resurrection on the next paint"
        );
        assert_eq!(dialog_widget(&f.root).phase, Phase::Shown);
        assert!(
            f.root.is_focus_active(),
            "the dialog keeps its own focus link"
        );
    }

    #[test]
    fn escape_still_dismisses_after_a_dead_space_down() {
        // The other half of the contract: ending the field's *IME* session must
        // not sever the dialog's own key chain. `Key` events are focus-routed
        // and never hit-tested, so a dialog that stopped claiming focus on a
        // dead-space Down would silently lose Escape.
        let area = Size::new(375.0, 667.0);
        let mut f = focused_field_dialog(area);

        f.root
            .event(&mut f.state, &ev(PointerPhase::Down, f.dead.x, f.dead.y));
        f.root
            .event(&mut f.state, &ev(PointerPhase::Up, f.dead.x, f.dead.y));
        assert!(
            f.root.is_focus_active(),
            "the dialog keeps the focus link the same dispatch's claim re-applied"
        );

        f.root.event(&mut f.state, &escape_event());
        assert_eq!(
            dialog_widget(&f.root).phase,
            Phase::Exit,
            "Escape still reaches the dialog after a dead-space blur"
        );
    }

    /// `ev` as a touch contact, the way the Android and iOS shells deliver it.
    fn touch(phase: PointerPhase, x: f64, y: f64) -> InputEvent {
        let InputEvent::Pointer(event) = ev(phase, x, y) else {
            unreachable!()
        };
        InputEvent::PointerContact {
            pointer_id: frust_core::event::PointerId::touch(0),
            event,
        }
    }

    #[test]
    fn action_down_leaves_the_field_session_intact() {
        // No pre-blur regression: tapping an action while the field is focused
        // activates it with the session untouched (the action row is an
        // interactive region, not dead space). A touch tap never claims focus.
        let area = Size::new(375.0, 667.0);
        let mut f = focused_field_dialog(area);
        let before = f.root.focus_ime_generation();

        f.root.event(
            &mut f.state,
            &touch(PointerPhase::Down, f.action.x, f.action.y),
        );
        assert!(
            f.root.ime_state().is_some(),
            "an action Down never ends the field's session"
        );
        assert_eq!(
            f.root.focus_ime_generation(),
            before,
            "and fires no focus/IME edge at all"
        );
        f.root.event(
            &mut f.state,
            &touch(PointerPhase::Up, f.action.x, f.action.y),
        );
        assert_eq!(dialog_widget(&f.root).phase, Phase::Shown);
    }

    #[test]
    fn a_mouse_press_on_an_action_keeps_the_field_surface() {
        let area = Size::new(375.0, 667.0);
        let mut f = focused_field_dialog(area);
        assert!(f.root.ime_state().is_some());

        f.root.event(
            &mut f.state,
            &ev(PointerPhase::Down, f.action.x, f.action.y),
        );
        // The dialog's chrome re-claims focus from the live chain, so the surface stays.
        assert!(
            f.root.ime_state().is_some(),
            "a mouse press on dialog chrome is a live re-claim and keeps the IME surface"
        );
    }

    /// A non-dismissable dialog over a real field and one 80x36 action that counts its taps.
    fn chrome_dialog(taps: &Rc<Cell<u32>>) -> GlyphDialogView<NavState> {
        let taps = Rc::clone(taps);
        glyph_dialog()
            .title("New token")
            .content(core_any::<NavState, _>(text_input(
                String::new(),
                |_s: &mut NavState, _v| {},
            )))
            .action(tap_action(80.0, 36.0, move |_s: &mut NavState| {
                taps.set(taps.get() + 1)
            }))
            .dismissable(false)
    }

    /// The field's and the action's centers in [`chrome_dialog`], read off a bare mount: a
    /// transparent page fills the window, so a navigator lays the panel out the same.
    fn chrome_dialog_targets(area: Size) -> (Point, Point) {
        let taps = Rc::new(Cell::new(0));
        let mut root: RenderRoot<NavState, GlyphDialogView<NavState>> = RenderRoot::new();
        let mut state = NavState::default();
        let mut tcx = TextContext::new();
        root.rebuild(&mut |_: &mut NavState| chrome_dialog(&taps), &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));
        let w = dialog_widget(&root);
        let center = |pod: &ChildPod| {
            Point::new(
                pod.origin().x + pod.size().width / 2.0,
                pod.origin().y + pod.size().height / 2.0,
            )
        };
        (
            center(w.body.as_ref().expect("the field")),
            center(w.actions.first().expect("one action")),
        )
    }

    /// The shipped shape: pushed as a navigator page, the dialog's claim on a press on its own
    /// chrome comes from its page's pod, an ancestor of the field's, not from the root widget.
    /// That claim is from the live focus chain, so the field's keyboard surface stays up and the
    /// focus holder generation stands, on an action and on the scrim alike.
    #[test]
    fn a_chrome_press_on_a_dialog_page_keeps_the_field_surface_and_holder() {
        let area = Size::new(375.0, 667.0);
        let (field, action) = chrome_dialog_targets(area);
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let mut tcx = TextContext::new();
        let taps = Rc::new(Cell::new(0u32));
        {
            let taps = Rc::clone(&taps);
            show_glyph_dialog(
                &controller,
                move || chrome_dialog(&taps),
                |_s: &mut NavState, _r: PopResult| {},
            );
        }
        // Settle the entrance; the last frame lands the dialog's focus-on-appear grant.
        for ms in [0.0, 400.0, 416.0] {
            root.rebuild(&mut app, &mut state);
            root.layout_with_text(area, &mut tcx as &mut dyn Any);
            root.paint(&mut Recorder::default(), ft_ms(ms));
        }
        assert!(root.is_focus_active(), "the dialog took the session");
        let mut tap = |root: &mut RenderRoot<NavState, NavigatorView<NavState>>, at: Point| {
            root.event(&mut state, &ev(PointerPhase::Down, at.x, at.y));
            root.event(&mut state, &ev(PointerPhase::Up, at.x, at.y));
        };

        tap(&mut root, field);
        let surface = root.ime_state();
        assert!(
            surface.is_some(),
            "precondition: the field owns the surface"
        );
        let holder = root.focus_holder_epoch();

        tap(&mut root, action);
        assert_eq!(
            taps.get(),
            1,
            "precondition: the press landed on the action"
        );
        assert_eq!(
            root.ime_state(),
            surface,
            "an action press keeps the surface"
        );
        assert_eq!(root.focus_holder_epoch(), holder, "and the holder");

        tap(&mut root, Point::new(5.0, 5.0));
        assert_eq!(
            controller.depth(),
            2,
            "the scrim does not dismiss this dialog"
        );
        assert_eq!(root.ime_state(), surface, "a scrim press keeps the surface");
        assert_eq!(root.focus_holder_epoch(), holder, "and the holder");
    }

    /// The dialog claims focus itself on a press that routes to an action, so
    /// the field's link is stranded with its raw flag still set (no router ends
    /// a link on a press that claims nothing through it). Tearing the field down
    /// in the next rebuild must not read that flag as the live session's and
    /// release the session the dialog now holds.
    #[test]
    fn dropping_a_field_the_dialog_took_the_session_from_releases_nothing() {
        let area = Size::new(375.0, 667.0);
        let mut f = focused_field_dialog(area);

        f.root.event(
            &mut f.state,
            &ev(PointerPhase::Down, f.action.x, f.action.y),
        );
        f.root
            .event(&mut f.state, &ev(PointerPhase::Up, f.action.x, f.action.y));
        assert!(f.root.is_focus_active(), "the dialog holds the session");
        let body = dialog_widget(&f.root).body.as_ref().expect("field");
        assert!(
            body.is_focused() && !body.holds_live_focus(),
            "precondition: the field's link is stranded, its raw flag still set"
        );

        f.state.field_gone = true;
        f.root.rebuild(&mut field_dialog, &mut f.state);
        assert!(
            f.root.is_focus_active(),
            "tearing down the stranded field releases nothing"
        );
        f.root.event(&mut f.state, &escape_event());
        assert_eq!(
            dialog_widget(&f.root).phase,
            Phase::Exit,
            "the dialog still owns its key chain"
        );
    }

    #[test]
    fn dead_space_down_with_no_focused_content_moves_nothing() {
        // The release is gated on the slot actually holding the session: a
        // dialog whose content was never focused must not publish a clear (it
        // would release a session owned somewhere else entirely).
        let area = Size::new(375.0, 667.0);
        let mut root: RenderRoot<FieldState, GlyphDialogView<FieldState>> = RenderRoot::new();
        let mut state = FieldState::default();
        let mut tcx = TextContext::new();
        root.rebuild(&mut field_dialog, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));

        let dead = {
            let w = dialog_widget(&root);
            Point::new(w.panel.x0 + 2.0, w.panel.y0 + 2.0)
        };
        let before = root.focus_ime_generation();
        root.event(&mut state, &ev(PointerPhase::Down, dead.x, dead.y));

        assert!(root.ime_state().is_none());
        assert_eq!(
            root.focus_ime_generation(),
            before + 1,
            "exactly one edge: the dialog's own first focus claim, no spurious release"
        );
        assert!(root.is_focus_active());
    }

    #[test]
    fn dead_space_down_ends_the_session_with_the_dialog_pushed_on_a_navigator() {
        // The shipped shape: pushed through `show_glyph_dialog`, so the
        // dialog's `EventCtx::has_focus()` comes from its page pod's recorded
        // flag rather than the root's seed. Geometry is computed from the
        // constants (mirroring `action_pops_with_a_value_via_navigator`) since
        // the widget is not reachable under the navigator.
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut root: RenderRoot<NavState, NavigatorView<NavState>> = RenderRoot::new();
        let mut app = app_page(&controller);
        let mut state = NavState::default();
        let area = Size::new(375.0, 667.0);

        root.rebuild(&mut app, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(area, &mut tcx as &mut dyn Any);

        let (field_w, field_h) = (200.0, 40.0);
        show_glyph_dialog(
            &controller,
            move || {
                glyph_dialog()
                    .title("Confirm")
                    .content(focus_field(field_w, field_h))
            },
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
        );
        root.rebuild(&mut app, &mut state);
        root.layout_with_text(area, &mut tcx as &mut dyn Any);
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0)); // settled: Shown

        // Title (20) + gap + the field, inside the padding; MIN_WIDTH wide.
        let panel_h = 2.0 * DIALOG_PADDING + TITLE_LINE_HEIGHT as f64 + TITLE_BODY_GAP + field_h;
        let panel_x = (area.width - MIN_WIDTH) / 2.0;
        let panel_y = (area.height - panel_h) / 2.0;
        let field = Point::new(
            panel_x + DIALOG_PADDING + field_w / 2.0,
            panel_y + DIALOG_PADDING + TITLE_LINE_HEIGHT as f64 + TITLE_BODY_GAP + field_h / 2.0,
        );
        let dead = Point::new(panel_x + 2.0, panel_y + 2.0);

        root.event(&mut state, &ev(PointerPhase::Down, field.x, field.y));
        root.event(&mut state, &ev(PointerPhase::Up, field.x, field.y));
        assert!(
            root.ime_state().is_some(),
            "precondition: the field owns a live IME session"
        );

        root.event(&mut state, &ev(PointerPhase::Down, dead.x, dead.y));
        root.event(&mut state, &ev(PointerPhase::Up, dead.x, dead.y));
        assert!(
            root.ime_state().is_none(),
            "the dead-space Down ended the session under the navigator too"
        );
        assert_eq!(controller.depth(), 2, "the dialog page is still pushed");

        // Drive frames: nothing pops, nothing resurrects the surface.
        root.paint(&mut Recorder::default(), ft_ms(500.0));
        root.paint(&mut Recorder::default(), ft_ms(800.0));
        root.rebuild(&mut app, &mut state);
        assert_eq!(controller.depth(), 2, "a dead-space tap is not a dismiss");
        assert!(state.results.is_empty());
        assert!(root.ime_state().is_none());
    }

    #[test]
    fn semantics_forwards_the_content_subtree() {
        fn logic(_s: &mut ()) -> GlyphDialogView<()> {
            glyph_dialog()
                .title("Confirm")
                .content(any::<(), _>(text("hello".to_string())))
        }
        let mut root: RenderRoot<(), GlyphDialogView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();

        let (_, dialog_node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Dialog)
            .expect("a Role::Dialog node is contributed");
        let (content_id, _) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Label && n.value() == Some("hello"))
            .expect("the content subtree's own semantics reached the tree — it was forwarded");
        assert!(
            dialog_node.children().contains(content_id),
            "the content node is a direct semantics child of the dialog container"
        );
    }

    // A fixed-size interactive leaf firing `on_tap` on up-inside (a dialog action
    // of known geometry, no text shaping) — mirrors the material dialog fixture.
    struct TapView<State: 'static> {
        size: Size,
        on_tap: Rc<dyn Fn(&mut State)>,
    }
    struct TapWidget {
        size: Size,
        on_tap: frust::authoring::ErasedCallback,
        captured: bool,
    }
    impl<State: 'static> View<State> for TapView<State> {
        type Element = TapWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> TapWidget {
            TapWidget {
                size: self.size,
                on_tap: frust::authoring::erase_callback(&self.on_tap),
                captured: false,
            }
        }
        fn rebuild(&self, _p: &Self, e: &mut TapWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            e.on_tap = frust::authoring::erase_callback(&self.on_tap);
            ChangeFlags::NONE
        }
    }
    impl Widget for TapWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(self.size)
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let InputEvent::Pointer(p) = event else {
                return EventResult::Ignored;
            };
            match p.phase {
                PointerPhase::Down => {
                    self.captured = true;
                    ctx.capture_pointer();
                    EventResult::Handled
                }
                PointerPhase::Up => {
                    if self.captured
                        && p.position.x >= 0.0
                        && p.position.y >= 0.0
                        && p.position.x < self.size.width
                        && p.position.y < self.size.height
                    {
                        (self.on_tap)(ctx);
                    }
                    self.captured = false;
                    EventResult::Handled
                }
                PointerPhase::Move => EventResult::Handled,
                PointerPhase::Cancel => {
                    self.captured = false;
                    EventResult::Handled
                }
            }
        }
    }
    fn tap_action<State: 'static>(
        w: f64,
        h: f64,
        on_tap: impl Fn(&mut State) + 'static,
    ) -> AnyView<State> {
        core_any::<State, _>(TapView {
            size: Size::new(w, h),
            on_tap: Rc::new(on_tap),
        })
    }

    // A fixed-size stand-in for a focused text field: claims focus and
    // publishes an ACTIVE IME surface on `Down`, exactly like `TextInput`'s
    // focus path, but with deterministic geometry (no text shaping) so a
    // navigator-hosted panel's dead space can be computed from the constants.
    struct FocusFieldView<State: 'static> {
        size: Size,
        _state: std::marker::PhantomData<State>,
    }
    struct FocusFieldWidget {
        size: Size,
    }
    impl<State: 'static> View<State> for FocusFieldView<State> {
        type Element = FocusFieldWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> FocusFieldWidget {
            FocusFieldWidget { size: self.size }
        }
        fn rebuild(
            &self,
            _p: &Self,
            _e: &mut FocusFieldWidget,
            _c: &mut BuildCtx<'_>,
        ) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for FocusFieldWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(self.size)
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let InputEvent::Pointer(p) = event else {
                return EventResult::Ignored;
            };
            if p.phase == PointerPhase::Down {
                ctx.request_focus();
                ctx.publish_ime_state(ImeState {
                    active: true,
                    editing: EditingState {
                        text: "hi".to_string(),
                        selection_base: 2,
                        selection_extent: 2,
                        composing_base: -1,
                        composing_extent: -1,
                    },
                    caret: Some(Rect::new(0.0, 0.0, 1.0, 12.0)),
                    hints: Default::default(),
                    suppress_soft_keyboard: false,
                    keyboard_type: KeyboardType::Text,
                });
            }
            EventResult::Handled
        }
    }
    fn focus_field<State: 'static>(w: f64, h: f64) -> AnyView<State> {
        core_any::<State, _>(FocusFieldView {
            size: Size::new(w, h),
            _state: std::marker::PhantomData,
        })
    }

    // -- The exit removes its own page and takes no input --------------------

    /// The rig's app logic: the one navigator, rebuilt each pass.
    type NavApp = Box<dyn FnMut(&mut NavState) -> NavigatorView<NavState>>;

    /// A navigator over one 400x600 root page, driven frame by frame.
    struct NavRig {
        root: RenderRoot<NavState, NavigatorView<NavState>>,
        app: NavApp,
        state: NavState,
        tcx: TextContext,
    }

    impl NavRig {
        fn new(controller: &NavigatorController<NavState>) -> Self {
            let mut rig = NavRig {
                root: RenderRoot::new(),
                app: Box::new({
                    let ctrl = controller.clone();
                    move |_: &mut NavState| {
                        navigator(&ctrl, || core_any::<NavState, _>(sized(400.0, 600.0)))
                    }
                }),
                state: NavState::default(),
                tcx: TextContext::new(),
            };
            rig.rebuild();
            rig
        }

        fn rebuild(&mut self) {
            self.root.rebuild(&mut self.app, &mut self.state);
            self.root
                .layout_with_text(Size::new(400.0, 600.0), &mut self.tcx as &mut dyn Any);
        }

        fn paint(&mut self, ms: f64) {
            self.root.paint(&mut Recorder::default(), ft_ms(ms));
        }

        fn event(&mut self, event: &InputEvent) {
            self.root.event(&mut self.state, event);
        }

        /// A tap on the scrim, outside every centered panel.
        fn tap_scrim(&mut self) {
            self.event(&ev(PointerPhase::Down, 5.0, 5.0));
            self.event(&ev(PointerPhase::Up, 5.0, 5.0));
        }

        /// A frame every 50ms from `from_ms` through `to_ms`, each followed by
        /// a rebuild and the navigator's result drain.
        fn pump(&mut self, from_ms: f64, to_ms: f64) {
            pump_frames(from_ms, to_ms, |t| {
                self.paint(t);
                self.rebuild();
                self.event(&ev(PointerPhase::Move, 5.0, 5.0));
            });
        }
    }

    /// Push a dialog whose content is a 200x40 [`probe`] into `content` and
    /// whose caller-set `on_close` counts into `closes`. In the 400x600 area
    /// the panel is `MIN_WIDTH` wide and 80px tall, centered, so the content
    /// spans `(70, 280)..(270, 320)`.
    fn show_probed_dialog(
        controller: &NavigatorController<NavState>,
        content: &Rc<ProbeHits>,
        closes: &Rc<Cell<u32>>,
    ) {
        let content = content.clone();
        let closes = closes.clone();
        show_glyph_dialog(
            controller,
            move || {
                let closes = closes.clone();
                glyph_dialog()
                    .content(probe(200.0, 40.0, &content))
                    .on_close(move || closes.set(closes.get() + 1))
            },
            |state: &mut NavState, result: PopResult| state.results.push(result.take::<bool>()),
        );
    }

    /// Tap one: the scrim starts the dialog's exit. Tap two: the app pushes a
    /// second transparent dialog on the same navigator while that exit runs.
    /// When the exit lands it removes the first dialog's own page — not the
    /// one now on top of it. Tap three dismisses the second dialog.
    #[test]
    fn an_exit_under_a_newly_pushed_dialog_removes_the_dialogs_own_page() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut rig = NavRig::new(&controller);
        let first = Rc::new(ProbeHits::default());
        let second = Rc::new(ProbeHits::default());
        let closes = Rc::new(Cell::new(0u32));
        show_probed_dialog(&controller, &first, &closes);
        rig.rebuild();
        rig.paint(0.0);
        rig.paint(400.0);
        assert_eq!(controller.depth(), 2, "the dialog is up");

        rig.tap_scrim();
        rig.paint(400.0); // seeds the exit
        let body = second.clone();
        show_glyph_dialog(
            &controller,
            move || glyph_dialog().content(probe(200.0, 40.0, &body)),
            |state: &mut NavState, _result: PopResult| state.covering_results += 1,
        );
        rig.rebuild();
        assert_eq!(
            controller.depth(),
            3,
            "the second dialog landed over the exit"
        );

        rig.pump(450.0, 1400.0);
        assert_eq!(
            rig.state.results,
            vec![None],
            "the first left with its result"
        );
        assert_eq!(
            rig.state.covering_results, 0,
            "the second was not popped for it"
        );
        assert_eq!(controller.depth(), 2, "root + the second dialog");
        assert_eq!(closes.get(), 1, "the caller's on_close ran once");
        first.paints.set(0);
        second.paints.set(0);
        rig.paint(1500.0);
        assert!(
            second.paints.get() > 0,
            "the second dialog is built and painting"
        );
        assert_eq!(first.paints.get(), 0, "the first dialog's page is gone");

        rig.tap_scrim();
        rig.pump(1550.0, 2000.0);
        assert_eq!(
            controller.depth(),
            1,
            "its own exit removed the second dialog"
        );
        assert_eq!(rig.state.covering_results, 1);
        assert_eq!(
            closes.get(),
            1,
            "the first dialog's on_close never ran again"
        );
    }

    /// An exiting dialog is still modal but no longer interactive: a tap on
    /// its content reaches no handler, and a scrim tap starts no second exit.
    #[test]
    fn a_tap_on_the_content_during_the_exit_reaches_no_handler() {
        let controller: NavigatorController<NavState> = NavigatorController::new();
        let mut rig = NavRig::new(&controller);
        let content = Rc::new(ProbeHits::default());
        let closes = Rc::new(Cell::new(0u32));
        show_probed_dialog(&controller, &content, &closes);
        rig.rebuild();
        rig.paint(0.0);
        rig.paint(400.0);

        // At rest the content row takes the tap: the probe sits where it lands.
        let (x, y) = (170.0, 300.0);
        rig.event(&ev(PointerPhase::Down, x, y));
        rig.event(&ev(PointerPhase::Up, x, y));
        assert_eq!(content.taps.get(), 1, "the content row is under the tap");

        rig.tap_scrim();
        rig.paint(500.0); // the exit begins, scrim still up
        rig.event(&ev(PointerPhase::Down, x, y));
        rig.event(&ev(PointerPhase::Up, x, y));
        rig.event(&escape_event());
        assert_eq!(
            content.downs.get(),
            1,
            "no Down reached the content mid-exit"
        );
        assert_eq!(content.taps.get(), 1, "and no tap completed");

        rig.tap_scrim();
        rig.pump(550.0, 1000.0);
        assert_eq!(closes.get(), 1, "one exit");
        assert_eq!(rig.state.results, vec![None], "one page removal");
        assert_eq!(controller.depth(), 1);
    }

    // -- Title trailing slot and explicit semantics label -----------------

    fn lay(w: &mut GlyphDialogWidget) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(Size::new(400.0, 600.0)))
    }

    fn dialog_label(view: GlyphDialogView<()>) -> Option<String> {
        let mut root: RenderRoot<(), GlyphDialogView<()>> = RenderRoot::new();
        let mut state = ();
        let mut view = Some(view);
        root.rebuild(
            &mut move |_s: &mut ()| view.take().expect("built once"),
            &mut state,
        );
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Dialog)
            .expect("a Role::Dialog node");
        node.label().map(str::to_string)
    }

    #[test]
    fn title_and_trailing_share_one_row_trailing_at_the_edge() {
        let view: GlyphDialogView<()> = glyph_dialog().title("Session").title_trailing(tap_action(
            40.0,
            40.0,
            |_s: &mut ()| {},
        ));
        let mut w = build(&view);
        lay(&mut w);
        let title = w.title.as_ref().expect("title");
        let trailing = w.title_trailing.as_ref().expect("trailing");
        let (t, r) = (title.size(), trailing.size());
        assert_eq!(r, Size::new(40.0, 40.0));
        assert_eq!(
            trailing.origin().x + r.width,
            w.panel.x1 - DIALOG_PADDING,
            "trailing sits on the trailing content edge"
        );
        assert!(title.origin().x + t.width + TITLE_TRAILING_GAP <= trailing.origin().x + 1e-6);
        // Both centred on the row, which is the taller of the two.
        let row_top = w.panel.y0 + DIALOG_PADDING;
        assert_eq!(trailing.origin().y, row_top);
        let title_mid = title.origin().y + t.height / 2.0;
        let trailing_mid = trailing.origin().y + r.height / 2.0;
        assert!(
            (title_mid - trailing_mid).abs() < 1e-6,
            "vertically centred"
        );
        assert_eq!(
            w.panel.height(),
            2.0 * DIALOG_PADDING + 40.0,
            "one row only"
        );
    }

    #[test]
    fn long_title_ellipsizes_on_one_line_before_the_trailing_slot() {
        let long = "An extremely long dialog title that cannot possibly fit beside the slot";
        let with: GlyphDialogView<()> =
            glyph_dialog()
                .title(long)
                .title_trailing(tap_action(40.0, 20.0, |_s: &mut ()| {}));
        let mut w = build(&with);
        lay(&mut w);
        let title = w.title.as_ref().expect("title");
        let trailing = w.title_trailing.as_ref().expect("trailing");
        assert!(
            title.origin().x + title.size().width + TITLE_TRAILING_GAP
                <= trailing.origin().x + 1e-6,
            "the title ends before the slot"
        );
        assert_eq!(
            title.size().height,
            f64::from(TITLE_LINE_HEIGHT),
            "one line"
        );

        // Without the slot the same title keeps wrapping.
        let without: GlyphDialogView<()> = glyph_dialog().title(long);
        let mut w2 = build(&without);
        lay(&mut w2);
        assert!(
            w2.title.as_ref().expect("title").size().height > f64::from(TITLE_LINE_HEIGHT),
            "no slot: today's wrapping"
        );
    }

    #[test]
    fn trailing_without_a_title_still_takes_a_title_row_at_the_edge() {
        let view: GlyphDialogView<()> = glyph_dialog()
            .title_trailing(tap_action(40.0, 30.0, |_s: &mut ()| {}))
            .body("Body");
        let mut w = build(&view);
        lay(&mut w);
        assert!(w.title.is_none());
        let trailing = w.title_trailing.as_ref().expect("trailing");
        assert_eq!(
            trailing.origin().x + trailing.size().width,
            w.panel.x1 - DIALOG_PADDING
        );
        assert_eq!(trailing.origin().y, w.panel.y0 + DIALOG_PADDING);
        let body = w.body.as_ref().expect("body");
        assert_eq!(
            body.origin().y,
            w.panel.y0 + DIALOG_PADDING + 30.0 + TITLE_BODY_GAP,
            "the body sits below the slot's row"
        );
    }

    #[test]
    fn a_button_in_the_trailing_slot_receives_its_tap() {
        #[derive(Default)]
        struct S {
            taps: u32,
        }
        let view: GlyphDialogView<S> =
            glyph_dialog()
                .title("T")
                .title_trailing(tap_action(40.0, 30.0, |s: &mut S| s.taps += 1));
        let mut root: RenderRoot<S, GlyphDialogView<S>> = RenderRoot::new();
        let mut state = S::default();
        let mut view = Some(view);
        root.rebuild(
            &mut move |_s: &mut S| view.take().expect("once"),
            &mut state,
        );
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);
        // Panel is MIN_WIDTH wide, 2*padding + 30 tall, centred in 400x600;
        // the slot's centre is on the trailing edge, inside the padding.
        let panel_w = MIN_WIDTH;
        let x = (400.0 - panel_w) / 2.0 + panel_w - DIALOG_PADDING - 20.0;
        let y = (600.0 - (2.0 * DIALOG_PADDING + 30.0)) / 2.0 + DIALOG_PADDING + 15.0;
        root.event(&mut state, &ev(PointerPhase::Down, x, y));
        root.event(&mut state, &ev(PointerPhase::Up, x, y));
        assert_eq!(state.taps, 1);
    }

    #[test]
    fn a_trailing_tap_during_the_exit_reaches_no_handler() {
        #[derive(Default)]
        struct S {
            taps: u32,
        }
        let mut root: RenderRoot<S, GlyphDialogView<S>> = RenderRoot::new();
        let mut state = S::default();
        let mut logic = |_s: &mut S| {
            glyph_dialog()
                .title("T")
                .title_trailing(tap_action(40.0, 30.0, |s: &mut S| s.taps += 1))
        };
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 600.0), &mut tcx as &mut dyn Any);
        let x = (400.0 - MIN_WIDTH) / 2.0 + MIN_WIDTH - DIALOG_PADDING - 20.0;
        let y = (600.0 - (2.0 * DIALOG_PADDING + 30.0)) / 2.0 + DIALOG_PADDING + 15.0;
        root.paint(&mut Recorder::default(), ft_ms(0.0));
        root.paint(&mut Recorder::default(), ft_ms(400.0));
        root.event(&mut state, &ev(PointerPhase::Down, x, y));
        root.event(&mut state, &ev(PointerPhase::Up, x, y));
        assert_eq!(state.taps, 1, "at rest the slot takes the tap");

        // A scrim tap starts the exit; taps during it reach nothing.
        root.event(&mut state, &ev(PointerPhase::Down, 5.0, 5.0));
        root.event(&mut state, &ev(PointerPhase::Up, 5.0, 5.0));
        root.paint(&mut Recorder::default(), ft_ms(450.0));
        root.event(&mut state, &ev(PointerPhase::Down, x, y));
        root.event(&mut state, &ev(PointerPhase::Up, x, y));
        assert_eq!(state.taps, 1, "no tap during the exit");
    }

    #[test]
    fn dialog_label_is_the_title_and_semantics_label_overrides() {
        let titled: GlyphDialogView<()> = glyph_dialog().title("Confirm");
        assert_eq!(dialog_label(titled).as_deref(), Some("Confirm"));
        let trailing: GlyphDialogView<()> = glyph_dialog()
            .title("Confirm")
            .title_trailing(tap_action(10.0, 10.0, |_s: &mut ()| {}));
        assert_eq!(dialog_label(trailing).as_deref(), Some("Confirm"));
        let overridden: GlyphDialogView<()> = glyph_dialog()
            .title("Confirm")
            .semantics_label("Session dialog");
        assert_eq!(dialog_label(overridden).as_deref(), Some("Session dialog"));
        let untitled: GlyphDialogView<()> = glyph_dialog()
            .title_trailing(tap_action(10.0, 10.0, |_s: &mut ()| {}))
            .semantics_label("Session dialog");
        assert_eq!(dialog_label(untitled).as_deref(), Some("Session dialog"));
    }

    #[test]
    fn a_dialog_without_the_new_setters_keeps_its_size() {
        let view: GlyphDialogView<()> = glyph_dialog().title("Hi").body("Body").action(tap_action(
            80.0,
            36.0,
            |_s: &mut ()| {},
        ));
        let mut w = build(&view);
        lay(&mut w);
        assert!(w.title_trailing.is_none());
        let title_h = w.title.as_ref().expect("title").size().height;
        let body_h = w.body.as_ref().expect("body").size().height;
        assert_eq!(
            w.panel.height(),
            DIALOG_PADDING
                + title_h
                + TITLE_BODY_GAP
                + body_h
                + BODY_ACTIONS_GAP
                + 36.0
                + DIALOG_PADDING,
            "title, body, actions stack exactly as before"
        );
        assert_eq!(w.panel.width(), MIN_WIDTH);
        assert_eq!(
            w.title.as_ref().expect("title").origin().y,
            w.panel.y0 + DIALOG_PADDING,
            "no centring offset without a slot"
        );
    }

    /// Records the solid brush colour of every glyph run painted.
    #[derive(Default)]
    struct RunColors(Vec<Color>);
    impl PaintScene for RunColors {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.0.push(c);
            }
        }
    }

    /// Lays out and paints a titled dialog with a trailing slot under `theme`,
    /// returning the title's glyph colour and the slot's size and offset from
    /// the panel's top-right corner.
    fn trailing_title_probe(theme: Option<&Theme>) -> (Color, Size, Point) {
        let view: GlyphDialogView<()> = glyph_dialog().title("Session").title_trailing(tap_action(
            40.0,
            40.0,
            |_s: &mut ()| {},
        ));
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let area = Size::new(400.0, 600.0);
        let mut lctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), theme.map(|t| t as &dyn Any));
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        w.phase = Phase::Shown;
        let mut pctx = PaintCtx::new(Point::ZERO, area);
        if let Some(t) = theme {
            pctx = pctx.with_theme(t);
        }
        let mut rec = RunColors::default();
        w.paint(&mut pctx, &mut rec);
        let slot = w.title_trailing.as_ref().expect("slot");
        let offset = Point::new(w.panel.x1 - slot.origin().x, slot.origin().y - w.panel.y0);
        (*rec.0.first().expect("title run"), slot.size(), offset)
    }

    #[test]
    fn title_colour_follows_the_theme_with_a_trailing_slot_laid_out_the_same() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(frust::Brightness::Light);
        let (dark_title, dark_size, dark_off) = trailing_title_probe(Some(&dark));
        let (light_title, light_size, light_off) = trailing_title_probe(Some(&light));
        assert_eq!(dark_title, dark.scheme().on_surface);
        assert_eq!(light_title, light.scheme().on_surface);
        assert_ne!(dark_title, light_title, "the title colour tracks the theme");
        // The slot child is laid out identically whatever the theme.
        assert_eq!(dark_size, Size::new(40.0, 40.0));
        assert_eq!(light_size, dark_size);
        assert_eq!(light_off, dark_off);
        let (_, bare_size, bare_off) = trailing_title_probe(None);
        assert_eq!(bare_size, dark_size);
        assert_eq!(bare_off, dark_off);
    }

    /// Where the text field sits in the dialog under test.
    #[derive(Clone, Copy)]
    enum FieldSlot {
        Content,
        TitleTrailing,
    }

    /// Taps a text field in `slot`, types "a", starts the exit, types "b";
    /// returns (focused after the tap, text after "a", text after the exit).
    fn type_into_slot(slot: FieldSlot) -> (bool, String, String) {
        #[derive(Default)]
        struct FieldState {
            text: String,
        }
        let field = || {
            core_any::<FieldState, _>(text_input(String::new(), |s: &mut FieldState, v| {
                s.text = v;
            }))
        };
        let base: GlyphDialogView<FieldState> = glyph_dialog().title("Rename");
        let view = match slot {
            FieldSlot::Content => base.content(field()),
            FieldSlot::TitleTrailing => base.title_trailing(field()),
        };
        let mut w = build(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let area = Size::new(400.0, 600.0);
        w.layout(&mut lctx, &BoxConstraints::tight(area));
        let pod = match slot {
            FieldSlot::Content => w.body.as_ref(),
            FieldSlot::TitleTrailing => w.title_trailing.as_ref(),
        }
        .expect("slot pod");
        let tap = Point::new(
            pod.origin().x + pod.size().width / 2.0,
            pod.origin().y + pod.size().height / 2.0,
        );
        let mut state = FieldState::default();
        let dispatch = |w: &mut GlyphDialogWidget, state: &mut FieldState, e: &InputEvent| {
            let s: &mut dyn Any = state;
            let mut ctx = EventCtx::new(s, Point::ZERO, area);
            w.event(&mut ctx, e)
        };
        let key = |c: &str| {
            InputEvent::Key(KeyEvent {
                key: Key::Character(c.to_string()),
                modifiers: Modifiers::default(),
                repeat: false,
            })
        };
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, tap.x, tap.y));
        let pod = match slot {
            FieldSlot::Content => w.body.as_ref(),
            FieldSlot::TitleTrailing => w.title_trailing.as_ref(),
        }
        .expect("slot pod");
        let focused = pod.is_focused();
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, tap.x, tap.y));
        dispatch(&mut w, &mut state, &key("a"));
        let typed = state.text.clone();
        w.begin_exit();
        dispatch(&mut w, &mut state, &key("b"));
        (focused, typed, state.text)
    }

    #[test]
    fn a_key_reaches_a_focused_trailing_child_like_content_but_not_while_exiting() {
        let content = type_into_slot(FieldSlot::Content);
        assert_eq!(content, (true, "a".to_string(), "a".to_string()));
        let trailing = type_into_slot(FieldSlot::TitleTrailing);
        assert_eq!(
            trailing, content,
            "the trailing slot takes focus and keys exactly as the content does, \
             and neither takes a key once the dialog is exiting"
        );
    }

    #[test]
    fn rebuild_swaps_the_trailing_slots_view() {
        let a: GlyphDialogView<()> =
            glyph_dialog()
                .title("T")
                .title_trailing(tap_action(40.0, 20.0, |_s: &mut ()| {}));
        let b: GlyphDialogView<()> = glyph_dialog()
            .title("T")
            .title_trailing(focus_field::<()>(60.0, 20.0));
        let mut w = build(&a);
        lay(&mut w);
        assert_eq!(w.title_trailing.as_ref().expect("slot").size().width, 40.0);
        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&b, &a, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(
            flags != ChangeFlags::NONE,
            "a swapped view dirties the dialog"
        );
        lay(&mut w);
        assert_eq!(w.title_trailing.as_ref().expect("slot").size().width, 60.0);

        // Removing and re-adding the slot builds and tears the pod.
        let none: GlyphDialogView<()> = glyph_dialog().title("T");
        View::<()>::rebuild(&none, &b, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(w.title_trailing.is_none());
        View::<()>::rebuild(&a, &none, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(w.title_trailing.is_some());
    }

    // -- Typeface: title and body follow their type-scale roles -----------

    #[cfg(feature = "bundled-fonts")]
    fn confirm(_: &mut ()) -> GlyphDialogView<()> {
        glyph_dialog().title("Confirm").body("Sure?")
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn title_and_body_paint_in_their_role_faces_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(confirm, crate::baseline(), Size::new(400.0, 600.0));
        // Title, body.
        assert_eq!(faces, [Face::SpaceMono, Face::PlexMono]);
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn title_and_body_follow_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(confirm, Size::new(400.0, 600.0));
        assert_eq!(before, [Face::SpaceMono, Face::PlexMono]);
        assert_eq!(after, [Face::PlexMono, Face::SpaceMono]);
    }
}
