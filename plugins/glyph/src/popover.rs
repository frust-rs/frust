//! Glyph anchored popover: a small floating panel that opens beside an anchor
//! rectangle and holds whatever view the app builds — a line of text, a few
//! rows, a button, a field. The details card beside a tile is the motivating
//! case. It is the free-content sibling of [`crate::menu`]: the same
//! navigator-modal plumbing, panel chrome and enter/exit staging, but generic
//! over the app's `State` (like [`crate::dialog`]) so the content can read and
//! mutate it.
//!
//! # Navigator-modal architecture
//!
//! [`show_glyph_popover`] pushes a [`GlyphPopoverView`] as a **transparent
//! navigator page** with [`TransitionSpec::NONE`]: the page below stays
//! visible (nothing is painted for the scrim, unlike a dialog's dimmed
//! barrier), and only the event pass treats "outside the panel" as a dismiss
//! gesture. Input reaches only the top page, so the popover is modal: a press
//! outside the panel never reaches the page below. The page is marked with a
//! [`PageToken`] and removed with [`NavigatorController::pop_page`] when the
//! exit lands, so a page the app pushed above the popover while it was exiting
//! stays.
//!
//! # Anchor contract
//!
//! [`glyph_popover`] takes the anchor as a `kurbo::Rect` **in window
//! coordinates** — the space a transparent full-page widget's own
//! `ctx.origin()`/`ctx.size()` describe, so no conversion happens at the push
//! site. The app captures it itself: a widget records its own painted bounds
//! during `paint`, or the app builds a small rect around a pointer position.
//! The layout protocol gives a widget no visibility upward, so there is no
//! ancestor-bounds query to make; a zero-size rect places against a point.
//!
//! # Placement
//!
//! Each layout measures the content under [`max_width`](GlyphPopoverView::max_width)
//! (default 320 px, the panel's own width cap, padding included) and the
//! window height less an 8 px margin top and bottom, then places the padded
//! panel with the shared anchored-overlay geometry (`frust_widgets::place`,
//! kept here as a private copy — see `place_panel`): on
//! [`side`](GlyphPopoverView::side) (default [`OverlaySide::Bottom`]), lined up
//! per [`align`](GlyphPopoverView::align) (default [`OverlayAlign::Start`]),
//! [`offset`](GlyphPopoverView::offset) px off the anchor (default 8), with the
//! collision flip and the clamp both on inside an 8 px window margin. A panel
//! that does not fit on the requested side opens on the opposite one when that
//! one fits, and the panel never leaves the window.
//!
//! Content taller than the window is not scrolled: the panel's height is
//! capped at the window height less the margins, and the content is clipped to
//! the panel. Wrap genuinely long content in your own scroller.
//!
//! `OverlaySide` and `OverlayAlign` are the framework's own types
//! (`frust::OverlaySide`, `frust::OverlayAlign`), re-exported from this module
//! so a Glyph-only app can name them as `frust_glyph::OverlaySide`.
//!
//! # Enter/exit staging
//!
//! The panel stages its own motion from `PaintCtx::frame_time`, with the
//! menu's timings: it scales `0.85 → 1.0` about the point of its edge that
//! faces the anchor while sliding 8 px in from the anchor's direction, over
//! the theme's `fast` duration and spatial curve (200 ms unthemed); the exit
//! reverses over the `instant` duration and exit curve (120 ms unthemed).
//! Only geometry animates; the fill, border and shadow are never faded.
//!
//! Under `reduce_motion` the geometry snaps: the panel paints at its resting
//! size and place from the first frame, and both phases collapse to a 100 ms
//! linear crossfade (the menu's reduce-motion rule).
//!
//! # Dismissal
//!
//! Every close — `Escape`, a press-and-release outside the panel, a routed
//! back press, and [`GlyphPopoverHandle::close`] — stages the same exit and
//! only then removes the page and calls [`on_close`](GlyphPopoverView::on_close),
//! exactly once. A press that starts inside the panel never dismisses, wherever
//! it is released. [`dismissable(false)`](GlyphPopoverView::dismissable)
//! disables the three user gestures (the page is pushed with
//! [`BackPolicy::DismissAnimated`] either way, and a back press is ignored
//! while the latest build is non-dismissable, so it has no visible effect);
//! the handle still closes it, since that is the app's own act. Once the exit
//! has begun the popover stays modal but routes no input to its content.
//!
//! # Input and focus
//!
//! Presses inside the panel go to the content first, so a button inside
//! works. The popover takes the focus session as it appears (an
//! [`AppearFocus`]) and re-claims it on every `Down`, so `Escape` works with no
//! press first; until its exit lands it registers a [`FocusScopeKey`], so focus
//! returns to the control that held it as the popover opened. Keys reach a
//! focused control inside the content first: `Escape` closes the popover only
//! when the content did not handle it. A press on the panel's own padding
//! while a field inside holds the session ends that session (the field blurs,
//! the keyboard retracts) without closing the popover — [`crate::dialog`]'s
//! "blur without dismiss" rule.
//!
//! # What it does not do
//!
//! - No arrow or neck pointing at the anchor.
//! - No internal scrolling (see Placement).
//! - No keyboard avoidance: the panel places against the whole window.
//! - One popover at a time is the app's concern: a second
//!   [`show_glyph_popover`] stacks another transparent page above the first.
//!
//! # Semantics
//!
//! The popover contributes one [`Role::Dialog`] container node with the
//! accesskit **modal** flag set, bounded by the panel and labelled by
//! [`semantics_label`](GlyphPopoverView::semantics_label); the content's own
//! nodes are its children. The page below takes no input while it is open,
//! as with the menu.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use frust::Theme;
use frust::authoring::Role;
use frust::authoring::{
    AnyView, AppearFocus, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EditingState, EventCtx,
    EventResult, FocusScopeKey, ImeState, InputEvent, Key, KeyboardType, LayoutCtx, NamedKey,
    PaintCtx, PaintScene, PointerPhase, SemanticsCtx, View, Widget, any,
};
use frust::{BackPolicy, NavigatorController, PageToken, PopResult, PushOptions};
use frust::{Curve, FrameTime, OverlayPlacement, Timing};
use frust::{TransitionDriver, TransitionSpec, make_driver};
use kurbo::{Affine, Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::press::presses;

/// The framework's anchored-overlay side and alignment, re-exported so a
/// Glyph-only app can name the arguments of [`GlyphPopoverView::side`] and
/// [`GlyphPopoverView::align`] without depending on `frust` by path.
pub use frust::{OverlayAlign, OverlaySide};

/// The window-edge margin the panel keeps, in logical px (the menu's
/// `WINDOW_MARGIN`).
const WINDOW_MARGIN: f64 = 8.0;
/// Padding between the panel's edge and its content, in logical px (an
/// original, hand-picked value: twice the menu's 6 px, since free content has
/// no row padding of its own).
const PANEL_PAD: f64 = 12.0;
/// Default panel width cap, padding included, in logical px.
const DEFAULT_MAX_WIDTH: f64 = 320.0;
/// Default gap between the anchor and the panel, in logical px.
const DEFAULT_OFFSET: f64 = 8.0;

/// Unthemed-fallback panel fill (Glyph dark `bg-overlay`, the menu's
/// `CONTAINER`).
const CONTAINER: Color = Color::from_rgb8(0x27, 0x2d, 0x3d);
/// Unthemed-fallback panel border (Glyph dark `border-bright`).
const BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);
/// Panel corner radius, unthemed (`--radius-md`, 10 px).
const RADIUS: f64 = 10.0;
const BORDER_WIDTH: f64 = 1.0;
/// Corner-rounding tolerance for the border stroke.
const PATH_TOLERANCE: f64 = 0.1;

/// Chrome-level shadow fallback (the menu's `0 16px 40px rgba(0,0,0,0.45)`).
const SHADOW_Y: f64 = 16.0;
const SHADOW_BLUR: f64 = 40.0;
const SHADOW_ALPHA: f32 = 0.45;
const SHADOW_BASE: Color = Color::from_rgb8(0x00, 0x00, 0x00);

/// Panel enter scale start (the menu's `scale(0.85)`).
const ENTER_SCALE_START: f64 = 0.85;
/// Panel enter slide distance, in logical px (the menu's `translateY(-8px)`,
/// here taken from whichever side the anchor is on).
const ENTER_SLIDE: f64 = 8.0;

/// Enter duration fallback (the menu's `.2s var(--ease-spring)`).
const ENTER_DURATION: Duration = Duration::from_millis(200);
/// Enter easing fallback (the menu's `--ease-spring`).
const ENTER_CURVE: Curve = Curve::Cubic(0.34, 1.4, 0.55, 1.0);
/// Exit duration fallback — faster than the enter.
const EXIT_DURATION: Duration = Duration::from_millis(120);
/// Exit easing fallback (`--ease-exit`).
const EXIT_CURVE: Curve = Curve::Cubic(0.4, 0.0, 1.0, 1.0);
/// `reduce_motion`'s collapsed crossfade duration (the menu's).
const REDUCE_MOTION_DURATION: Duration = Duration::from_millis(100);

fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

fn reduce_motion(theme: Option<&Theme>) -> bool {
    theme.map(|t| t.motion.reduce_motion).unwrap_or(false)
}

/// The `(enter, exit)` [`Timing`]s — a copy of `crate::menu`'s
/// `resolve_timings` (private there), so both surfaces move alike.
fn resolve_timings(theme: Option<&Theme>) -> (Timing, Timing) {
    if reduce_motion(theme) {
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

fn resolve_border(theme: Option<&Theme>) -> Color {
    match theme {
        Some(t) => t.scheme().outline,
        None => BORDER,
    }
}

fn resolve_radius(theme: Option<&Theme>) -> f64 {
    match theme {
        Some(t) => t.shape.medium,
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
        None => (SHADOW_Y, SHADOW_BLUR, with_alpha(SHADOW_BASE, SHADOW_ALPHA)),
    }
}

fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// An inactive IME surface: publishing it ends the live focus session (a copy
/// of `crate::dialog`'s private helper — see its docs).
fn cleared_ime_state() -> ImeState {
    ImeState {
        active: false,
        editing: EditingState {
            text: String::new(),
            selection_base: -1,
            selection_extent: -1,
            composing_base: -1,
            composing_extent: -1,
        },
        caret: None,
        content_type: Default::default(),
        suppress_soft_keyboard: false,
        keyboard_type: KeyboardType::Text,
        alt_is_meta: false,
    }
}

// ---------------------------------------------------------------------------
// Placement — a private copy of `frust_widgets::place`
// ---------------------------------------------------------------------------
//
// The facade re-exports `OverlaySide`, `OverlayAlign` and `OverlayPlacement`
// but not the pure `place` function, and this crate depends on `frust` alone,
// so the geometry is copied here verbatim (plus the side it landed on, which
// the enter staging needs). A test checks it against `frust_widgets::place`
// over a grid of anchors; drop the copy once the facade exports `place`.

/// `area` inset by `padding`, or `area` itself when the inset would invert it.
fn field(area: Rect, padding: f64) -> Rect {
    let inset = area.inset(-padding);
    if inset.width() > 0.0 && inset.height() > 0.0 {
        inset
    } else {
        area
    }
}

/// Whether a `content`-sized surface fits on `side` of `anchor` inside `field`.
fn fits(side: OverlaySide, anchor: Rect, content: Size, field: Rect, offset: f64) -> bool {
    match side {
        OverlaySide::Top => anchor.y0 - offset - content.height >= field.y0,
        OverlaySide::Bottom => anchor.y1 + offset + content.height <= field.y1,
        OverlaySide::Left => anchor.x0 - offset - content.width >= field.x0,
        OverlaySide::Right => anchor.x1 + offset + content.width <= field.x1,
    }
}

/// The cross-axis start coordinate for `align` over the anchor span `[a0, a1]`.
fn align_start(align: OverlayAlign, a0: f64, a1: f64, extent: f64) -> f64 {
    match align {
        OverlayAlign::Start => a0,
        OverlayAlign::Center => (a0 + a1) / 2.0 - extent / 2.0,
        OverlayAlign::End => a1 - extent,
    }
}

/// Shift `rect` back inside `field`, keeping its size (the start edge wins).
fn clamp_into(rect: Rect, field: Rect) -> Rect {
    let x = rect.x0.min(field.x1 - rect.width()).max(field.x0);
    let y = rect.y0.min(field.y1 - rect.height()).max(field.y0);
    Rect::from_origin_size(Point::new(x, y), rect.size())
}

/// `frust_widgets::place`, also returning the side the panel landed on.
fn place_panel(
    anchor: Rect,
    content: Size,
    area: Rect,
    placement: OverlayPlacement,
) -> (Rect, OverlaySide) {
    let field = field(area, placement.padding);
    let mut side = placement.side;
    if placement.flip
        && !fits(side, anchor, content, field, placement.offset)
        && fits(side.opposite(), anchor, content, field, placement.offset)
    {
        side = side.opposite();
    }
    let origin = match side {
        OverlaySide::Top => Point::new(
            align_start(placement.align, anchor.x0, anchor.x1, content.width),
            anchor.y0 - placement.offset - content.height,
        ),
        OverlaySide::Bottom => Point::new(
            align_start(placement.align, anchor.x0, anchor.x1, content.width),
            anchor.y1 + placement.offset,
        ),
        OverlaySide::Left => Point::new(
            anchor.x0 - placement.offset - content.width,
            align_start(placement.align, anchor.y0, anchor.y1, content.height),
        ),
        OverlaySide::Right => Point::new(
            anchor.x1 + placement.offset,
            align_start(placement.align, anchor.y0, anchor.y1, content.height),
        ),
    };
    let rect = Rect::from_origin_size(origin, content);
    let rect = if placement.clamp {
        clamp_into(rect, field)
    } else {
        rect
    };
    (rect, side)
}

// ---------------------------------------------------------------------------
// The view
// ---------------------------------------------------------------------------

/// A state-free close callback, fired once from paint when the exit lands.
type OnClose = Rc<dyn Fn()>;

/// A declarative Glyph anchored popover. See the [module docs](self).
pub struct GlyphPopoverView<State: 'static> {
    anchor: Rect,
    content: AnyView<State>,
    side: OverlaySide,
    align: OverlayAlign,
    offset: f64,
    max_width: f64,
    dismissable: bool,
    on_close: Option<OnClose>,
    semantics_label: Option<String>,
    /// The shared close-signal cell (back press and handle) — wired
    /// internally by [`show_glyph_popover`].
    dismiss_signal: Option<Rc<Cell<u64>>>,
    /// The navigator's back-press cell, wired internally likewise.
    back_signal: Option<Rc<Cell<u64>>>,
}

/// Create a popover anchored to `anchor` (a window-coordinate rect — see the
/// [module docs](self)'s "Anchor contract") holding `content`. Shown through
/// [`show_glyph_popover`], its page is removed for you when it closes; hosted
/// by the app itself, [`on_close`](GlyphPopoverView::on_close) is where the app
/// removes it.
pub fn glyph_popover<State: 'static>(
    anchor: Rect,
    content: impl View<State>,
) -> GlyphPopoverView<State> {
    GlyphPopoverView {
        anchor,
        content: AnyView::new(content),
        side: OverlaySide::Bottom,
        align: OverlayAlign::Start,
        offset: DEFAULT_OFFSET,
        max_width: DEFAULT_MAX_WIDTH,
        dismissable: true,
        on_close: None,
        semantics_label: None,
        dismiss_signal: None,
        back_signal: None,
    }
}

/// PascalCase alias for [`glyph_popover`], matching the widget-fn vocabulary.
#[allow(non_snake_case)]
pub fn GlyphPopover<State: 'static>(
    anchor: Rect,
    content: impl View<State>,
) -> GlyphPopoverView<State> {
    glyph_popover(anchor, content)
}

impl<State: 'static> GlyphPopoverView<State> {
    /// The side of the anchor the panel opens on (default
    /// [`OverlaySide::Bottom`]); it flips to the opposite side when it does
    /// not fit there and does fit there.
    pub fn side(mut self, side: OverlaySide) -> Self {
        self.side = side;
        self
    }

    /// How the panel lines up with the anchor on the cross axis (default
    /// [`OverlayAlign::Start`]: leading edges flush below or above, top edges
    /// flush beside).
    pub fn align(mut self, align: OverlayAlign) -> Self {
        self.align = align;
        self
    }

    /// The gap between the anchor and the panel, in logical px (default 8).
    pub fn offset(mut self, offset: f64) -> Self {
        self.offset = offset;
        self
    }

    /// Cap the panel's width, padding included, in logical px (default 320).
    /// The window's own width less its margins caps it further.
    pub fn max_width(mut self, max_width: f64) -> Self {
        self.max_width = max_width;
        self
    }

    /// Whether the user can close the popover with `Escape`, an outside
    /// press-and-release or a back press (default `true`). `false` disables
    /// all three; [`GlyphPopoverHandle::close`] still closes it.
    pub fn dismissable(mut self, dismissable: bool) -> Self {
        self.dismissable = dismissable;
        self
    }

    /// Set the state-free close callback, invoked once, from paint, when the
    /// exit lands, whichever way the popover was closed.
    ///
    /// Shown through [`show_glyph_popover`], the popover's own page is removed
    /// first and this runs afterwards, so it must not pop.
    pub fn on_close<F: Fn() + 'static>(mut self, on_close: F) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }

    /// The accessibility label of the popover's `Role::Dialog` container.
    pub fn semantics_label(mut self, label: impl Into<String>) -> Self {
        self.semantics_label = Some(label.into());
        self
    }

    fn placement(&self) -> OverlayPlacement {
        OverlayPlacement {
            side: self.side,
            align: self.align,
            offset: self.offset,
            flip: true,
            clamp: true,
            padding: WINDOW_MARGIN,
        }
    }
}

/// A programmatic close handle for one popover pushed by
/// [`show_glyph_popover`]. Cheap and cloneable; every clone drives the same
/// popover.
#[derive(Clone, Debug)]
pub struct GlyphPopoverHandle {
    /// The popover's close-signal cell, observed by the widget's `paint`.
    signal: Rc<Cell<u64>>,
}

impl GlyphPopoverHandle {
    /// Close the popover the way the user's own gestures do: stage the exit,
    /// then remove the page and call `on_close` once. Idempotent, inert once
    /// the popover is exiting or gone, and works on a
    /// [`dismissable(false)`](GlyphPopoverView::dismissable) popover. Asks
    /// for a frame itself, so a close from a timer starts on a still screen.
    pub fn close(&self) {
        self.signal.set(self.signal.get().wrapping_add(1));
        frust::request_repaint();
    }
}

/// Push `build`'s popover as a transparent navigator page and return its
/// [`GlyphPopoverHandle`]. `on_result` receives the value the page pops with:
/// empty for every close the popover stages itself, or whatever the content
/// pops with through `controller.pop_with_result(..)` (which removes the page
/// at once, with no exit and no `on_close`).
///
/// The staged close removes the popover's own page (by [`PageToken`]) and then
/// runs any [`on_close`](GlyphPopoverView::on_close) `build`'s view carries,
/// each exactly once. `build` is re-invoked on every navigator rebuild to diff
/// the content and is never called at push time; the
/// [`dismissable`](GlyphPopoverView::dismissable) flag of the latest build
/// decides whether a back press, Escape or an outside press closes. A close
/// requested through the returned handle at any time after this returns,
/// including before the page first builds, closes the popover exactly once.
///
/// ```ignore
/// let details = show_glyph_popover(
///     &state.nav,
///     move || glyph_popover(tile_rect, column((text("Build 412"), close_button))),
///     |_state: &mut State, _result: PopResult| {},
/// );
/// // …later:
/// details.close();
/// ```
pub fn show_glyph_popover<State, B, R>(
    controller: &NavigatorController<State>,
    build: B,
    on_result: R,
) -> GlyphPopoverHandle
where
    State: 'static,
    B: Fn() -> GlyphPopoverView<State> + 'static,
    R: Fn(&mut State, PopResult) + 'static,
{
    let close_ctrl = controller.clone();
    // Two cells: the returned handle's (always honoured) and the navigator's
    // back press (honoured by the widget only while the view the page last
    // built is `dismissable`). The page always takes `DismissAnimated`, so no
    // build is needed at push time to choose a back policy: a back press on a
    // non-dismissable popover is consumed and ignored, which is a veto.
    let signal = Rc::new(Cell::new(0u64));
    let widget_signal = signal.clone();
    let back = Rc::new(Cell::new(0u64));
    let widget_back = back.clone();
    let token = PageToken::new();
    let options = PushOptions::transparent()
        .transition(TransitionSpec::NONE)
        .back(BackPolicy::DismissAnimated)
        .dismiss_signal(back)
        .on_result(on_result)
        .token(token.clone());
    controller.push_with_options(
        move || {
            let ctrl = close_ctrl.clone();
            let token = token.clone();
            let mut view = build();
            // Compose, never clobber: the caller's own `on_close` runs after
            // the page removal.
            let caller_close = view.on_close.take();
            let mut view = view.on_close(move || {
                ctrl.pop_page(&token);
                if let Some(on_close) = &caller_close {
                    on_close();
                }
            });
            view.dismiss_signal = Some(widget_signal.clone());
            view.back_signal = Some(widget_back.clone());
            any::<State, _>(view)
        },
        options,
    );
    GlyphPopoverHandle { signal }
}

// ---------------------------------------------------------------------------
// The widget
// ---------------------------------------------------------------------------

/// The popover's enter/exit lifecycle phase (the menu's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Enter,
    Shown,
    Exit,
    Dismissed,
}

/// The retained widget for a [`GlyphPopoverView`]. See the [module docs](self).
pub struct GlyphPopoverWidget {
    anchor: Rect,
    placement: OverlayPlacement,
    max_width: f64,
    content: ChildPod,
    dismissable: bool,
    on_close: Option<OnClose>,
    semantics_label: Option<String>,
    dismiss_signal: Option<Rc<Cell<u64>>>,
    last_seen_dismiss: u64,
    /// The navigator's back-press cell for a pushed popover. A bump closes
    /// only while `dismissable` holds.
    back_signal: Option<Rc<Cell<u64>>>,
    last_seen_back: u64,
    /// The panel rect in the widget's local (window) space.
    panel: Rect,
    /// The side the panel landed on after the collision flip.
    placed_side: OverlaySide,
    phase: Phase,
    driver: Option<TransitionDriver>,
    /// An outside-or-panel press is in flight on the barrier.
    scrim_captured: bool,
    /// Whether that press started outside the panel.
    scrim_down_outside: bool,
    appear: AppearFocus,
    focus_scope: FocusScopeKey,
}

impl GlyphPopoverWidget {
    fn begin_exit(&mut self) {
        if matches!(self.phase, Phase::Enter | Phase::Shown) {
            self.phase = Phase::Exit;
            self.driver = None;
        }
    }

    fn is_exiting(&self) -> bool {
        matches!(self.phase, Phase::Exit | Phase::Dismissed)
    }

    fn observe_dismiss_signal(&mut self) {
        if let Some(signal) = &self.dismiss_signal {
            let current = signal.get();
            if current != self.last_seen_dismiss {
                self.last_seen_dismiss = current;
                self.begin_exit();
            }
        }
        if let Some(signal) = &self.back_signal {
            let current = signal.get();
            if current != self.last_seen_back {
                self.last_seen_back = current;
                if self.dismissable {
                    self.begin_exit();
                }
            }
        }
    }

    /// Advance the phase machine to `now`, returning `(progress, animating)`:
    /// `progress` is 0 at rest-hidden and 1 at rest-shown.
    fn advance(&mut self, now: FrameTime, enter: Timing, exit: Timing) -> (f64, bool) {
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
                (adv.value, !adv.done)
            }
            Phase::Shown => (1.0, false),
            Phase::Exit => {
                let adv = self
                    .driver
                    .get_or_insert_with(|| make_driver(exit).0)
                    .advance(now);
                let q = adv.value.clamp(0.0, 1.0);
                if adv.done {
                    self.phase = Phase::Dismissed;
                    self.driver = None;
                    if let Some(on_close) = &self.on_close {
                        on_close();
                    }
                }
                (1.0 - q, !adv.done)
            }
            Phase::Dismissed => (0.0, false),
        }
    }

    /// The point of the panel's anchor-facing edge the scale pivots on, and
    /// the unit direction the panel slides in from.
    fn pivot_and_slide(&self, panel: Rect) -> (Point, Vec2) {
        let cx = ((self.anchor.x0 + self.anchor.x1) / 2.0).clamp(panel.x0, panel.x1);
        let cy = ((self.anchor.y0 + self.anchor.y1) / 2.0).clamp(panel.y0, panel.y1);
        match self.placed_side {
            OverlaySide::Bottom => (Point::new(cx, panel.y0), Vec2::new(0.0, -1.0)),
            OverlaySide::Top => (Point::new(cx, panel.y1), Vec2::new(0.0, 1.0)),
            OverlaySide::Right => (Point::new(panel.x0, cy), Vec2::new(-1.0, 0.0)),
            OverlaySide::Left => (Point::new(panel.x1, cy), Vec2::new(1.0, 0.0)),
        }
    }
}

impl<State: 'static> View<State> for GlyphPopoverView<State> {
    type Element = GlyphPopoverWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphPopoverWidget {
        GlyphPopoverWidget {
            anchor: self.anchor,
            placement: self.placement(),
            max_width: self.max_width,
            content: frust::authoring::build_child(&self.content, ctx),
            dismissable: self.dismissable,
            on_close: self.on_close.clone(),
            semantics_label: self.semantics_label.clone(),
            dismiss_signal: self.dismiss_signal.clone(),
            // The baseline is the value the cells had when
            // `show_glyph_popover` made them (0), not their value now, so a
            // close requested before this first build still starts the exit.
            last_seen_dismiss: 0,
            back_signal: self.back_signal.clone(),
            last_seen_back: 0,
            panel: Rect::ZERO,
            placed_side: self.side,
            phase: Phase::Enter,
            driver: None,
            scrim_captured: false,
            scrim_down_outside: false,
            appear: AppearFocus::new(),
            focus_scope: FocusScopeKey::new(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphPopoverWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = frust::authoring::rebuild_child(
            &prev.content,
            &self.content,
            &mut element.content,
            ctx,
        );
        let placement = self.placement();
        if element.anchor != self.anchor
            || element.placement != placement
            || element.max_width != self.max_width
        {
            element.anchor = self.anchor;
            element.placement = placement;
            element.max_width = self.max_width;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        element.dismissable = self.dismissable;
        // Closures aren't comparable; reinstall the close adapter.
        element.on_close = self.on_close.clone();
        element.semantics_label = self.semantics_label.clone();
        let signal_changed = self.dismiss_signal.as_ref().map(Rc::as_ptr)
            != element.dismiss_signal.as_ref().map(Rc::as_ptr);
        if signal_changed {
            element.last_seen_dismiss = self.dismiss_signal.as_ref().map(|s| s.get()).unwrap_or(0);
        }
        element.dismiss_signal = self.dismiss_signal.clone();
        let back_changed = self.back_signal.as_ref().map(Rc::as_ptr)
            != element.back_signal.as_ref().map(Rc::as_ptr);
        if back_changed {
            element.last_seen_back = self.back_signal.as_ref().map(|s| s.get()).unwrap_or(0);
        }
        element.back_signal = self.back_signal.clone();
        flags
    }

    fn teardown(&self, element: &mut GlyphPopoverWidget, ctx: &mut BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.content, &mut element.content, ctx);
    }
}

impl Widget for GlyphPopoverWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let area_w = finite_or_zero(bc.max().width);
        let area_h = finite_or_zero(bc.max().height);

        let panel_max_w = finite_or_zero(self.max_width.min(area_w - 2.0 * WINDOW_MARGIN));
        let panel_max_h = finite_or_zero(area_h - 2.0 * WINDOW_MARGIN);
        let content_max = Size::new(
            (panel_max_w - 2.0 * PANEL_PAD).max(0.0),
            (panel_max_h - 2.0 * PANEL_PAD).max(0.0),
        );
        let content = self
            .content
            .layout_child(ctx, &BoxConstraints::loose(content_max));
        let panel_size = Size::new(
            (content.width + 2.0 * PANEL_PAD).min(panel_max_w),
            (content.height + 2.0 * PANEL_PAD).min(panel_max_h),
        );

        let area = Rect::new(0.0, 0.0, area_w, area_h);
        let (panel, side) = place_panel(self.anchor, panel_size, area, self.placement);
        self.panel = panel;
        self.placed_side = side;
        self.content
            .set_origin(Point::new(panel.x0 + PANEL_PAD, panel.y0 + PANEL_PAD));

        bc.constrain(Size::new(area_w, area_h))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.observe_dismiss_signal();
        // Read before the exit can land below, so the scope is held through
        // the paint that fires the close and ends on the next one.
        let scope_open = self.phase != Phase::Dismissed;
        let (enter, exit) = resolve_timings(Theme::from_paint_ctx(ctx));
        let (progress, animating) = self.advance(ctx.frame_time(), enter, exit);
        // The scope first, so it records the opener; then the host's bind,
        // before the content paints, so a field inside that autofocuses binds
        // later and keeps the session.
        if scope_open {
            ctx.register_focus_scope(self.focus_scope);
        }
        let appearing = matches!(self.phase, Phase::Enter | Phase::Shown);
        self.appear.paint(ctx, appearing);
        let theme = Theme::from_paint_ctx(ctx);
        let reduced = reduce_motion(theme);

        let origin = ctx.origin().to_vec2();
        let panel = self.panel + origin;
        // Reduced motion: geometry at rest, a crossfade instead. Otherwise:
        // scale about the anchor-facing edge and slide in from the anchor.
        let (transform, fade) = if reduced {
            (Affine::IDENTITY, progress.clamp(0.0, 1.0) as f32)
        } else {
            let (pivot, dir) = self.pivot_and_slide(panel);
            let scale = ENTER_SCALE_START + (1.0 - ENTER_SCALE_START) * progress;
            let slide = dir * (ENTER_SLIDE * (1.0 - progress.clamp(0.0, 1.0)));
            (
                Affine::translate(slide)
                    * Affine::translate(pivot.to_vec2())
                    * Affine::scale(scale)
                    * Affine::translate(-pivot.to_vec2()),
                1.0,
            )
        };
        let faded = fade < 1.0;
        if faded {
            scene.push_layer(ctx.origin(), ctx.size(), fade);
        }
        scene.push_transform(transform);

        let panel_origin = panel.origin();
        let panel_size = panel.size();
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
        // Resolved before the content paints (which borrows `ctx` mutably);
        // the border strokes over the clipped content's edge.
        let border = resolve_border(theme);

        // Content taller (or wider) than the capped panel is clipped to it.
        scene.push_clip_rounded(panel_origin, panel_size, radius);
        self.content.paint_child(ctx, scene);
        scene.pop_clip();

        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, panel_size), radius);
        scene.stroke_path(
            panel_origin,
            &rr.to_path(PATH_TOLERANCE),
            BORDER_WIDTH,
            &Brush::Solid(border),
        );

        scene.pop_transform();
        if faded {
            scene.pop_layer();
        }

        // Keep frames coming while animating, and for one frame past
        // Dismissed so the rebuild that applies the pop runs.
        if animating || self.phase == Phase::Dismissed {
            ctx.request_frame();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Claim focus on every Down: the root reads a Down that bubbles no
        // claim as a blur, and the claim is the popover's own key chain (keys
        // are focus-routed). Re-claiming while focused is a no-op; do not
        // add a claim-once guard.
        let pointer_down = matches!(event, InputEvent::Pointer(p) if p.phase == PointerPhase::Down);
        if pointer_down {
            ctx.request_focus();
        }
        // Whether the content held the live session on the way into this
        // Down (the live link composed with `has_focus`, never the raw flag).
        let content_held_session =
            pointer_down && ctx.has_focus() && self.content.holds_live_focus();

        // An exiting popover stays modal but routes no user input to its
        // content; a Cancel still reaches it so an in-flight gesture can end.
        if self.is_exiting() && !event.is_broadcast() {
            if let InputEvent::Pointer(p) = event {
                if matches!(p.phase, PointerPhase::Up | PointerPhase::Cancel) {
                    self.scrim_captured = false;
                }
                if p.phase == PointerPhase::Cancel {
                    frust::authoring::route_event_single(&mut self.content, ctx, event);
                }
            }
            return EventResult::Handled;
        }

        // The content first: a button inside takes its press, and a focused
        // control inside takes its keys before the Escape check below.
        if frust::authoring::route_event_single(&mut self.content, ctx, event)
            == EventResult::Handled
        {
            return EventResult::Handled;
        }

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
                // A press on the panel's own padding while a field inside
                // held the session: end that session, keep the popover open.
                if content_held_session && !down_outside {
                    ctx.publish_ime_state(cleared_ime_state());
                    self.content.set_focused(false);
                }
                // A secondary press is swallowed but arms no dismiss.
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
                if self.dismissable && self.scrim_down_outside && released_outside {
                    self.begin_exit();
                }
                self.scrim_captured = false;
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                self.scrim_captured = false;
                EventResult::Handled
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let o = ctx.origin();
        let p = self.panel;
        let bounds = frust::accesskit::Rect {
            x0: o.x + p.x0,
            y0: o.y + p.y0,
            x1: o.x + p.x1,
            y1: o.y + p.y1,
        };
        let label = self.semantics_label.as_deref();
        ctx.push_container(
            Role::Dialog,
            |node| {
                node.set_modal();
                node.set_bounds(bounds);
                if let Some(label) = label {
                    node.set_label(label);
                }
            },
            |ctx| self.content.semantics_child(ctx),
        );
    }

    frust::authoring::visit_children!(content);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ProbeHits, probe, pump_frames};
    use frust::NavigatorView;
    use frust::authoring::text::TextContext;
    use frust::authoring::{KeyEvent, Modifiers, PointerButton, PointerEvent, any as core_any};
    use frust::text;
    use frust_core::RenderRoot;
    use frust_widgets::navigator;
    use std::any::Any;

    const AREA: Size = Size::new(400.0, 600.0);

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

    #[derive(Default)]
    struct Recorder {
        transforms: Vec<Affine>,
        layers: Vec<f32>,
        clips: Vec<(Point, Size)>,
        rrects: Vec<(Point, Size)>,
    }
    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, _r: f64, _c: Color) {
            self.rrects.push((o, s));
        }
        fn push_transform(&mut self, t: Affine) {
            self.transforms.push(t);
        }
        fn push_layer(&mut self, _o: Point, _s: Size, alpha: f32) {
            self.layers.push(alpha);
        }
        fn push_clip_rounded(&mut self, o: Point, s: Size, _r: f64) {
            self.clips.push((o, s));
        }
    }

    // -- Widget-level geometry -------------------------------------------------

    fn widget(view: &GlyphPopoverView<()>) -> GlyphPopoverWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn laid(view: GlyphPopoverView<()>) -> GlyphPopoverWidget {
        let mut w = widget(&view);
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::tight(AREA));
        w
    }

    fn content(w: f64, h: f64) -> crate::test_support::Probe {
        probe(w, h, &Rc::new(ProbeHits::default()))
    }

    #[test]
    fn opens_below_the_anchor_with_leading_edges_flush() {
        let anchor = Rect::new(40.0, 100.0, 140.0, 130.0);
        let w = laid(glyph_popover(anchor, content(120.0, 40.0)));
        assert_eq!(w.placed_side, OverlaySide::Bottom);
        assert_eq!(w.panel.x0, anchor.x0, "start-aligned");
        assert_eq!(w.panel.y0, anchor.y1 + DEFAULT_OFFSET, "below, 8 px off");
        assert_eq!(
            w.panel.size(),
            Size::new(120.0 + 2.0 * PANEL_PAD, 40.0 + 2.0 * PANEL_PAD),
            "the panel wraps the content"
        );
        assert_eq!(
            w.content.origin(),
            Point::new(w.panel.x0 + PANEL_PAD, w.panel.y0 + PANEL_PAD)
        );
    }

    #[test]
    fn flips_above_an_anchor_near_the_bottom_edge() {
        let anchor = Rect::new(40.0, 560.0, 140.0, 590.0);
        let w = laid(glyph_popover(anchor, content(120.0, 40.0)));
        assert_eq!(w.placed_side, OverlaySide::Top);
        assert_eq!(w.panel.y1, anchor.y0 - DEFAULT_OFFSET, "above, 8 px off");
        assert_eq!(w.panel.x0, anchor.x0);
    }

    #[test]
    fn clamps_inside_the_right_window_margin() {
        let anchor = Rect::new(370.0, 100.0, 400.0, 130.0);
        let w = laid(glyph_popover(anchor, content(120.0, 40.0)));
        assert_eq!(w.panel.x1, AREA.width - WINDOW_MARGIN);
        assert!(w.panel.x0 >= WINDOW_MARGIN);
        assert_eq!(w.panel.y0, anchor.y1 + DEFAULT_OFFSET);
    }

    #[test]
    fn max_width_caps_the_panel() {
        let anchor = Rect::new(40.0, 100.0, 140.0, 130.0);
        let w = laid(glyph_popover(anchor, content(1000.0, 40.0)));
        assert_eq!(w.panel.width(), DEFAULT_MAX_WIDTH, "the default cap");
        let w = laid(glyph_popover(anchor, content(1000.0, 40.0)).max_width(200.0));
        assert_eq!(w.panel.width(), 200.0);
        assert_eq!(w.content.size().width, 200.0 - 2.0 * PANEL_PAD);
    }

    #[test]
    fn side_align_and_offset_steer_the_panel() {
        let anchor = Rect::new(100.0, 200.0, 140.0, 240.0);
        let w = laid(
            glyph_popover(anchor, content(60.0, 40.0))
                .side(OverlaySide::Right)
                .align(OverlayAlign::End)
                .offset(4.0),
        );
        assert_eq!(w.placed_side, OverlaySide::Right);
        assert_eq!(w.panel.x0, anchor.x1 + 4.0);
        assert_eq!(w.panel.y1, anchor.y1, "trailing (bottom) edges flush");
    }

    #[test]
    fn content_taller_than_the_window_is_capped_and_clipped() {
        let anchor = Rect::new(40.0, 100.0, 140.0, 130.0);
        let mut w = laid(glyph_popover(anchor, content(120.0, 5000.0)));
        assert_eq!(w.panel.height(), AREA.height - 2.0 * WINDOW_MARGIN);
        assert!(w.panel.y0 >= WINDOW_MARGIN && w.panel.y1 <= AREA.height - WINDOW_MARGIN);
        let mut rec = Recorder::default();
        w.paint(
            &mut PaintCtx::for_test(Point::ZERO, AREA, ft_ms(0.0)),
            &mut rec,
        );
        assert_eq!(rec.clips, vec![(w.panel.origin(), w.panel.size())]);
    }

    /// The private `place_panel` copy agrees with `frust_widgets::place` on
    /// every side and alignment, across anchors that do and don't fit.
    #[test]
    fn placement_copy_matches_the_framework_place() {
        let area = Rect::new(0.0, 0.0, 400.0, 600.0);
        let sides = [
            OverlaySide::Top,
            OverlaySide::Bottom,
            OverlaySide::Left,
            OverlaySide::Right,
        ];
        let aligns = [OverlayAlign::Start, OverlayAlign::Center, OverlayAlign::End];
        for side in sides {
            for align in aligns {
                for (x, y) in [(0.0, 0.0), (180.0, 280.0), (380.0, 580.0), (390.0, 10.0)] {
                    for size in [Size::new(80.0, 60.0), Size::new(500.0, 700.0)] {
                        let anchor = Rect::new(x, y, x + 20.0, y + 20.0);
                        let placement = OverlayPlacement {
                            side,
                            align,
                            offset: 8.0,
                            flip: true,
                            clamp: true,
                            padding: WINDOW_MARGIN,
                        };
                        let (ours, _) = place_panel(anchor, size, area, placement);
                        let theirs = frust_widgets::place(anchor, size, area, placement);
                        assert_eq!(ours, theirs, "{side:?} {align:?} at ({x}, {y}) {size:?}");
                    }
                }
            }
        }
    }

    // -- Reduce motion ---------------------------------------------------------

    #[test]
    fn reduce_motion_snaps_the_geometry_and_crossfades_fast() {
        let anchor = Rect::new(40.0, 100.0, 140.0, 130.0);
        let mut theme = crate::baseline();
        theme.motion.reduce_motion = true;
        let mut w = laid(glyph_popover(anchor, content(120.0, 40.0)));

        let mut rec = Recorder::default();
        w.paint(
            &mut PaintCtx::for_test(Point::ZERO, AREA, ft_ms(0.0)).with_theme(&theme),
            &mut rec,
        );
        assert_eq!(rec.transforms, vec![Affine::IDENTITY], "no scale, no slide");
        assert_eq!(rec.layers, vec![0.0], "a crossfade from transparent");
        assert_eq!(rec.rrects[0], (w.panel.origin(), w.panel.size()));
        w.paint(
            &mut PaintCtx::for_test(Point::ZERO, AREA, ft_ms(100.0)).with_theme(&theme),
            &mut Recorder::default(),
        );
        assert_eq!(w.phase, Phase::Shown, "in at 100 ms");

        // Without reduce motion the first frame is scaled.
        let mut plain = laid(glyph_popover(anchor, content(120.0, 40.0)));
        let mut rec = Recorder::default();
        plain.paint(
            &mut PaintCtx::for_test(Point::ZERO, AREA, ft_ms(0.0)).with_theme(&crate::baseline()),
            &mut rec,
        );
        assert_ne!(rec.transforms[0], Affine::IDENTITY);
        assert!(rec.layers.is_empty(), "the panel is never faded");

        // The exit is 100 ms too.
        w.begin_exit();
        for ms in [200.0, 300.0] {
            w.paint(
                &mut PaintCtx::for_test(Point::ZERO, AREA, ft_ms(ms)).with_theme(&theme),
                &mut Recorder::default(),
            );
        }
        assert_eq!(w.phase, Phase::Dismissed);
    }

    // -- Semantics ---------------------------------------------------------------

    #[test]
    fn semantics_is_a_labelled_modal_container_holding_the_content() {
        fn logic(_s: &mut ()) -> GlyphPopoverView<()> {
            glyph_popover(
                Rect::new(40.0, 100.0, 140.0, 130.0),
                core_any::<(), _>(text("hello".to_string())),
            )
            .semantics_label("Build details")
        }
        let mut root: RenderRoot<(), GlyphPopoverView<()>> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(AREA, &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Dialog)
            .expect("a Role::Dialog node");
        assert!(node.is_modal());
        assert_eq!(node.label(), Some("Build details"));
        let (content_id, _) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Label && n.value() == Some("hello"))
            .expect("the content's own node");
        assert!(node.children().contains(content_id));
    }

    // -- Navigator-hosted --------------------------------------------------------

    #[derive(Default)]
    struct NavState {
        /// Taps on the button inside the popover.
        inside_taps: u32,
        /// Taps on the button covering the page below.
        below_taps: u32,
        /// Results delivered to `show_glyph_popover`'s `on_result`.
        results: u32,
    }

    /// A fixed-size leaf that runs `on_tap` on an up-inside press.
    struct TapView {
        size: Size,
        on_tap: Rc<dyn Fn(&mut NavState)>,
    }
    struct TapWidget {
        size: Size,
        on_tap: frust::authoring::ErasedCallback,
        captured: bool,
    }
    impl View<NavState> for TapView {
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
                }
                PointerPhase::Up => {
                    let inside = Rect::from_origin_size(Point::ZERO, self.size);
                    if self.captured && inside.contains(p.position) {
                        (self.on_tap)(ctx);
                    }
                    self.captured = false;
                }
                PointerPhase::Cancel => self.captured = false,
                PointerPhase::Move => {}
            }
            EventResult::Handled
        }
    }
    fn tap(w: f64, h: f64, on_tap: impl Fn(&mut NavState) + 'static) -> TapView {
        TapView {
            size: Size::new(w, h),
            on_tap: Rc::new(on_tap),
        }
    }

    /// A focusable leaf that takes focus on a press and consumes `Escape`
    /// while focused, counting each one — a field that handles the key itself.
    struct EscapeEater(Rc<Cell<u32>>);
    struct EscapeEaterW(Rc<Cell<u32>>);
    impl View<NavState> for EscapeEater {
        type Element = EscapeEaterW;
        fn build(&self, _c: &mut BuildCtx<'_>) -> EscapeEaterW {
            EscapeEaterW(self.0.clone())
        }
        fn rebuild(&self, _p: &Self, _e: &mut EscapeEaterW, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }
    impl Widget for EscapeEaterW {
        fn layout(&mut self, _c: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(120.0, 40.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            match event {
                InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                    ctx.request_focus();
                    EventResult::Handled
                }
                InputEvent::Pointer(_) => EventResult::Handled,
                InputEvent::Key(k) if k.key == Key::Named(NamedKey::Escape) => {
                    self.0.set(self.0.get() + 1);
                    EventResult::Handled
                }
                _ => EventResult::Ignored,
            }
        }
        fn is_focusable(&self) -> bool {
            true
        }
    }

    /// The anchor every navigator test opens against: the 144x64 panel
    /// (120x40 content plus padding) lands at `(40, 138)..(184, 202)`, its
    /// content at `(52, 150)..(172, 190)`.
    const ANCHOR: Rect = Rect::new(40.0, 100.0, 140.0, 130.0);
    const INSIDE_CONTENT: (f64, f64) = (100.0, 170.0);
    const INSIDE_PADDING: (f64, f64) = (45.0, 142.0);
    const OUTSIDE: (f64, f64) = (300.0, 500.0);

    type NavApp = Box<dyn FnMut(&mut NavState) -> NavigatorView<NavState>>;

    /// A navigator over one full-page button, driven frame by frame.
    struct Rig {
        controller: NavigatorController<NavState>,
        root: RenderRoot<NavState, NavigatorView<NavState>>,
        app: NavApp,
        state: NavState,
        tcx: TextContext,
        clock_ms: f64,
        closes: Rc<Cell<u32>>,
    }

    impl Rig {
        fn new() -> Self {
            let controller: NavigatorController<NavState> = NavigatorController::new();
            let ctrl = controller.clone();
            let mut rig = Rig {
                controller,
                root: RenderRoot::new(),
                app: Box::new(move |_: &mut NavState| {
                    navigator(&ctrl, || {
                        core_any::<NavState, _>(tap(400.0, 600.0, |s| s.below_taps += 1))
                    })
                }),
                state: NavState::default(),
                tcx: TextContext::new(),
                clock_ms: 0.0,
                closes: Rc::new(Cell::new(0)),
            };
            rig.rebuild();
            rig
        }

        fn rebuild(&mut self) {
            self.root.rebuild(&mut self.app, &mut self.state);
            self.root
                .layout_with_text(AREA, &mut self.tcx as &mut dyn Any);
        }

        /// Push a popover over `content` at [`ANCHOR`], counting `on_close`
        /// into `closes`, then run it in.
        fn show<C>(&mut self, dismissable: bool, content: C) -> GlyphPopoverHandle
        where
            C: Fn() -> AnyView<NavState> + 'static,
        {
            let closes = self.closes.clone();
            let handle = show_glyph_popover(
                &self.controller,
                move || {
                    let closes = closes.clone();
                    glyph_popover(ANCHOR, content())
                        .dismissable(dismissable)
                        .on_close(move || closes.set(closes.get() + 1))
                },
                |state: &mut NavState, _result: PopResult| state.results += 1,
            );
            self.settle();
            assert_eq!(self.controller.depth(), 2, "the popover is up");
            handle
        }

        fn show_button(&mut self, dismissable: bool) -> GlyphPopoverHandle {
            self.show(dismissable, || {
                core_any::<NavState, _>(tap(120.0, 40.0, |s| s.inside_taps += 1))
            })
        }

        /// Half a second of frames: past every ramp, and past the rebuild a
        /// pop or a focus grant is owed to.
        fn settle(&mut self) {
            let from = self.clock_ms + 50.0;
            let to = self.clock_ms + 500.0;
            pump_frames(from, to, |t| {
                self.root.paint(&mut Recorder::default(), ft_ms(t));
                self.rebuild();
                self.root
                    .event(&mut self.state, &ev(PointerPhase::Move, 1.0, 1.0));
            });
            self.clock_ms = to;
        }

        fn tap_at(&mut self, (x, y): (f64, f64)) {
            self.root
                .event(&mut self.state, &ev(PointerPhase::Down, x, y));
            self.root
                .event(&mut self.state, &ev(PointerPhase::Up, x, y));
            self.settle();
        }

        fn escape(&mut self) {
            self.root.event(&mut self.state, &escape_event());
            self.settle();
        }

        fn assert_closed_once(&self) {
            assert_eq!(self.controller.depth(), 1, "the popover's page is gone");
            assert_eq!(self.closes.get(), 1, "on_close ran once");
            assert_eq!(self.state.results, 1, "one page removal");
        }
    }

    #[test]
    fn escape_closes_and_calls_on_close_once() {
        let mut rig = Rig::new();
        rig.show_button(true);
        rig.escape();
        rig.assert_closed_once();
        rig.escape();
        assert_eq!(rig.closes.get(), 1, "a second Escape closes nothing more");
    }

    #[test]
    fn outside_press_and_release_closes_an_inside_press_does_not() {
        let mut rig = Rig::new();
        rig.show_button(true);
        rig.tap_at(INSIDE_CONTENT);
        rig.tap_at(INSIDE_PADDING);
        assert_eq!(rig.controller.depth(), 2, "inside presses keep it open");
        // A press that starts inside and is released outside is not a dismiss.
        rig.root.event(
            &mut rig.state,
            &ev(PointerPhase::Down, INSIDE_PADDING.0, INSIDE_PADDING.1),
        );
        rig.root
            .event(&mut rig.state, &ev(PointerPhase::Up, OUTSIDE.0, OUTSIDE.1));
        rig.settle();
        assert_eq!(rig.controller.depth(), 2);
        assert_eq!(rig.closes.get(), 0);

        rig.tap_at(OUTSIDE);
        rig.assert_closed_once();
    }

    #[test]
    fn a_back_press_closes_through_the_staged_exit() {
        let mut rig = Rig::new();
        rig.show_button(true);
        rig.controller.request_back();
        rig.settle();
        rig.assert_closed_once();
    }

    #[test]
    fn dismissable_false_ignores_the_gestures_but_the_handle_closes() {
        let mut rig = Rig::new();
        let handle = rig.show_button(false);
        rig.escape();
        rig.tap_at(OUTSIDE);
        rig.controller.request_back();
        rig.settle();
        assert_eq!(rig.controller.depth(), 2, "still open");
        assert_eq!(rig.closes.get(), 0);

        handle.close();
        handle.close();
        rig.settle();
        rig.assert_closed_once();
    }

    /// Push without settling, so the page is not yet built.
    fn show_unbuilt(rig: &mut Rig, dismissable: bool) -> GlyphPopoverHandle {
        let closes = rig.closes.clone();
        show_glyph_popover(
            &rig.controller,
            move || {
                let closes = closes.clone();
                glyph_popover(
                    ANCHOR,
                    core_any::<NavState, _>(tap(120.0, 40.0, |s| s.inside_taps += 1)),
                )
                .dismissable(dismissable)
                .on_close(move || closes.set(closes.get() + 1))
            },
            |state: &mut NavState, _result: PopResult| state.results += 1,
        )
    }

    #[test]
    fn a_close_before_the_page_mounts_still_closes_once() {
        for dismissable in [true, false] {
            let mut rig = Rig::new();
            let handle = show_unbuilt(&mut rig, dismissable);
            handle.close();
            handle.close();
            rig.settle();
            rig.assert_closed_once();
        }
    }

    #[test]
    fn show_does_not_build_at_push_time_and_the_latest_flag_wins() {
        let mut rig = Rig::new();
        let builds = Rc::new(Cell::new(0u32));
        let counter = builds.clone();
        let flag = Rc::new(Cell::new(false));
        let f = flag.clone();
        show_glyph_popover(
            &rig.controller,
            move || {
                counter.set(counter.get() + 1);
                glyph_popover(ANCHOR, core_any::<NavState, _>(tap(120.0, 40.0, |_| {})))
                    .dismissable(f.get())
            },
            |_: &mut NavState, _: PopResult| {},
        );
        assert_eq!(builds.get(), 0, "no build to peek at the flag");
        rig.settle();
        rig.controller.request_back();
        rig.settle();
        assert_eq!(
            rig.controller.depth(),
            2,
            "built non-dismissable: back vetoed"
        );
        flag.set(true);
        rig.settle();
        rig.controller.request_back();
        rig.settle();
        assert_eq!(
            rig.controller.depth(),
            1,
            "a later dismissable build is honoured"
        );
    }

    #[test]
    fn the_handle_closes_a_dismissable_popover_once() {
        let mut rig = Rig::new();
        let handle = rig.show_button(true);
        handle.clone().close();
        rig.escape();
        rig.settle();
        rig.assert_closed_once();
    }

    #[test]
    fn a_button_inside_takes_its_press_and_mutates_state() {
        let mut rig = Rig::new();
        rig.show_button(true);
        rig.tap_at(INSIDE_CONTENT);
        rig.tap_at(INSIDE_CONTENT);
        assert_eq!(rig.state.inside_taps, 2);
        assert_eq!(rig.state.below_taps, 0);
        assert_eq!(rig.controller.depth(), 2);
    }

    #[test]
    fn an_outside_press_never_reaches_the_page_below() {
        let mut rig = Rig::new();
        rig.tap_at(OUTSIDE);
        assert_eq!(rig.state.below_taps, 1, "the page's button works bare");

        rig.show_button(true);
        rig.tap_at(OUTSIDE);
        assert_eq!(
            rig.state.below_taps, 1,
            "the dismissing press was swallowed"
        );
        rig.assert_closed_once();
    }

    #[test]
    fn escape_goes_to_a_focused_control_inside_first() {
        let mut rig = Rig::new();
        let eaten = Rc::new(Cell::new(0u32));
        let counter = eaten.clone();
        rig.show(true, move || {
            core_any::<NavState, _>(EscapeEater(counter.clone()))
        });
        rig.tap_at(INSIDE_CONTENT);
        rig.escape();
        assert_eq!(eaten.get(), 1, "the focused control handled Escape");
        assert_eq!(rig.controller.depth(), 2, "so the popover stayed open");
    }

    #[test]
    fn content_is_inert_while_the_exit_runs() {
        let mut rig = Rig::new();
        rig.show_button(true);
        rig.root.event(&mut rig.state, &escape_event());
        rig.root
            .paint(&mut Recorder::default(), ft_ms(rig.clock_ms));
        let (x, y) = INSIDE_CONTENT;
        rig.root
            .event(&mut rig.state, &ev(PointerPhase::Down, x, y));
        rig.root.event(&mut rig.state, &ev(PointerPhase::Up, x, y));
        rig.settle();
        assert_eq!(rig.state.inside_taps, 0);
        rig.assert_closed_once();
    }
}
