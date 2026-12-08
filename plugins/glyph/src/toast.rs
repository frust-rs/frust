//! Glyph toast + host/queue: a status-dot +
//! message bubble ([`Toast`]), and [`ToastHost`] — the retained overlay
//! widget that plays a queue of toast requests one at a time with authored
//! enter/hold/exit motion and a 2.4s auto-dismiss.
//!
//! # Toast (the leaf)
//!
//! [`ToastView`]/[`ToastWidget`]: a status dot + message row painted on the
//! Glyph "overlay" surface role (`colors.surface_container_highest` — the
//! same `bg-overlay` token [`super::progress`]'s track uses; the Glyph source
//! doesn't name toast explicitly, but it *is* an overlay surface, so this
//! reuses the role rather than inventing a new one), `shape.medium` corner
//! radius (Glyph's canonical `--radius-md` = 10px), and the Glyph toast
//! elevation recipe
//! (`elevation.level4.shadow(brightness)` — exactly `0 12px 32px` dark /
//! `rgba(...,.12)` light, the cited toast shadow). The dot
//! color follows [`ToastVariant`]: `Plain` (default) is the accent
//! (`colors.primary`); `Info`/`Success`/`Warning` resolve `StatusPalette`
//! (Glyph's success/warning/info extension); `Error` resolves
//! `colors.error` (a first-class `ColorScheme` role). Message color is
//! `colors.on_surface` — the same label-color simplification
//! `material::chips` documents (not the more precise
//! `on_surface_container_highest`, which `TextView` has no themed role for
//! yet). The message's family is the live theme's `bodyMedium` type-scale
//! role (IBM Plex Mono under Glyph's own scale), resolved by the `Text` child
//! at layout via `.themed_family(..)`, so a theme swap repaints it; unthemed,
//! it keeps `Text`'s own system family.
//!
//! # ToastHost + queue policy
//!
//! [`ToastHostView`] takes a `Vec<String>` FIFO snapshot (the app's own
//! growing request log — see [`show`]) every rebuild; [`ToastHostWidget`]
//! retains a `next_index` cursor plus at most one [`ActiveToast`] — **v1
//! policy: exactly one visible toast at a time, queued FIFO**, never
//! stacked. `rebuild` is where all queue bookkeeping happens (building/
//! tearing down the active [`ChildPod`] needs a [`frust::authoring::BuildCtx`],
//! unavailable from `layout`/`paint`): a `Done` active toast is torn down and
//! `next_index` advances; if nothing is active and a next request exists, it
//! starts fresh. The host never mutates the *view-supplied* queue itself
//! (the controlled-component idiom `docs/CODE_STANDARDS.md` names) — it only
//! reads a fresh snapshot each rebuild and clamps its own cursor to it.
//!
//! **Known v1 limitation:** since the queue is the app's own ever-growing
//! `Vec`, a very long-running session accumulates every message ever shown,
//! and the app cannot safely trim it from the outside. The host's cursor and
//! whether a toast is active are retained state the app cannot observe, and
//! both matter: while a toast plays, `next_index` still points AT its entry
//! and only advances past it when it finishes (in `maybe_advance_queue`,
//! after `rebuild`'s clamp), so cutting the vec to a length at or below that
//! index — clearing it included — makes the post-finish advance land past
//! the new end, and the next message pushed there is skipped, never shown.
//! Draining from the front shifts every pending entry under the cursor and
//! skips or loses them. Only removing entries strictly after the one being
//! shown is harmless (it cancels pending toasts), and the app cannot tell
//! which one that is. Treat the vec as append-only and bound growth at the
//! producers instead (rate-limit what can be triggered repeatedly), as
//! `examples/native-widgets-demo` does; a later revision may expose a
//! consumed count so an app can trim what the host is provably done with.
//!
//! # Anchoring (framework-side positioning)
//!
//! [`ToastHostWidget::layout`] fills the incoming max constraints (a
//! [`frust::Stack`] loosens its children, so the host spans the whole stack)
//! rather than sizing to the active toast's own content, and positions the
//! toast internally per [`ToastAnchor`] (`.anchor()` on [`ToastHostView`],
//! default [`ToastAnchor::BottomCenter`]) — apps no longer wrap the host in
//! their own `Align`. Margins are [`EDGE_MARGIN`] (10px) from the anchored
//! edges, additionally widened by [`frust::authoring::WindowInsets::padding`] on
//! those same edges (`ctx.window_insets()`, **not** `view_insets` — IME
//! avoidance stays out of scope for v1) so a bottom toast clears gesture-nav
//! insets with no app-side `SafeArea`. The host itself stays
//! **event-transparent**: it never overrides `Widget::event`, so the
//! default no-op (`EventResult::Ignored`) lets every pointer event — inside
//! or outside the toast's own (smaller) rect — pass through to whatever the
//! host overlays. Enter/exit motion follows the anchored edge: bottom
//! anchors rise from below (a positive slide offset settling to zero);
//! top anchors drop from above (the pre-existing negative-offset motion) —
//! see [`ToastAnchor::is_top`].
//!
//! # Timeline
//!
//! Enter: 220ms (`MotionScheme::durations.base`) with the Glyph spatial
//! easing (`Cubic(0.34, 1.35, 0.64, 1.0)` — an authored overshoot); a
//! vertical slide from [`ENTER_OFFSET_FRACTION`] (140%) of the toast's own
//! height above its resting position, plus a fade. Hold: exactly
//! [`HOLD_DURATION`] (2.4s — the Glyph source's authored
//! auto-dismiss value), advanced via **`FrameTime` differencing, never
//! `Instant::now()`** (`docs/CODE_STANDARDS.md`'s No-`Instant::now()` rule).
//! Exit: 150ms (`durations.fast`) with the Glyph exit easing
//! (`Cubic(0.4, 0.0, 1.0, 1.0)`), fading/sliding back out. `reduce_motion`
//! collapses both enter and exit to a single fast (120ms) linear crossfade
//! (no slide) — the Details' "toast becomes fast crossfade" rule, mirroring
//! `nav::transition::resolve_spec`'s reduce-motion collapse.
//!
//! All three durations/easings are **exact source values** (see
//! `MotionScheme::glyph`'s doc comment), not approximations — only
//! [`ENTER_OFFSET_FRACTION`] (the slide distance) is this widget's own choice.
//!
//! # Typed host: [`toast_host_with`]
//!
//! A second, separate host over [`ToastSpec`] entries (title, body view,
//! actions, close, per-toast duration or sticky). It is **controlled**: the
//! app owns the list, every entry reports exactly one [`ToastDismiss`] through
//! its `on_dismiss`, and the app removes the entry then. The exit starts at the
//! dismissal; removing a still-shown entry plays its exit too. Entries are
//! keyed by `.id(..)`, else by their text (title and message), so a rebuild
//! never restarts a timer; without an id a toast whose text changes (a
//! progress message) is new on each change and restarts. Entries of one key
//! keep their order; when the list holds fewer of a key, the dismissed or
//! exiting ones go first (oldest first), then the oldest shown: a dismissed
//! entry only finishes its exit and is dropped, never taking a live
//! duplicate's place. Equal toasts are otherwise indistinguishable (removing
//! one and pushing its twin in one update reads as no change); give repeated
//! toasts an id. The newest [`GlyphToastHostView::max_visible`] stay up; an older
//! one past that count is dismissed with [`ToastDismiss::Replaced`]. Unlike the
//! string host it takes input, but only inside its cards: action and close
//! buttons press, hover, take Tab focus and answer Enter/Space; Escape inside a
//! dismissible card dismisses it. A timed hold pauses while the card is hovered
//! or holds focus; a sticky card requests no frames at rest. Both hosts share
//! the surface painting and the enter/hold/exit timeline ([`Timeline`]).

use std::any::Any;
use std::cell::Cell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::time::Duration;

use frust::authoring::text::FontWeight;
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedArgCallback,
    ErasedCallback, EventCtx, EventResult, InputEvent, Key, KeyEvent, LayoutCtx, NamedKey,
    PaintCtx, PaintScene, PointerPhase, PointerSource, SemanticsCtx, ThemeTextColor, ThemeTextType,
    View, Widget, WindowEdgeInsets, any, build_child, erase_callback, erase_callback_arg,
    event_child_reporting_claim, mark_pending_result_flush, rebuild_child,
    retire_stale_focus_links, route_event_single, teardown_child,
};
use frust::authoring::{Role, TypedArgCallback};
use frust::{Curve, FrameTime, TextView};
use frust::{StatusPalette, Theme};
use kurbo::{Affine, Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::press::presses;
use crate::slot::reconcile_view_slot;

use frust::Timing;
use frust::{TransitionDriver, make_driver};

// ---------------------------------------------------------------------
// Toast (the leaf)
// ---------------------------------------------------------------------

/// A toast's status-dot color category. See the [module docs](self).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ToastVariant {
    /// The plain accent dot (default) — no particular status.
    #[default]
    Plain,
    Info,
    Success,
    Warning,
    Error,
}

/// The row height floor, in logical px (a one-line toast never shrinks below
/// this). An original, hand-picked value.
const MIN_HEIGHT: f64 = 44.0;
/// Horizontal padding around the content row. An original, hand-picked value.
const PAD_X: f64 = 14.0;
/// Vertical padding above/below the content when the message wraps taller
/// than [`MIN_HEIGHT`] would otherwise need. An original, hand-picked value.
const PAD_Y: f64 = 10.0;
/// Gap between the status dot and the message text. An original, hand-picked value.
const DOT_GAP: f64 = 10.0;
/// Status-dot diameter. This widget's own choice.
const DOT_DIAMETER: f64 = 8.0;

/// Unthemed corner-radius fallback — Glyph's canonical `--radius-md` (10px).
const FALLBACK_RADIUS: f64 = 10.0;
/// Unthemed surface fallback — Glyph dark's `bg-overlay` (`#272d3d`), the
/// same role [`super::progress`]'s track uses.
const FALLBACK_SURFACE: Color = Color::from_rgb8(0x27, 0x2d, 0x3d);
/// Unthemed dot fallbacks, one per [`ToastVariant`] — Glyph dark's amber
/// accent / cyan info / success / warning / error tokens.
const FALLBACK_PLAIN: Color = Color::from_rgb8(0xff, 0xb6, 0x27);
const FALLBACK_INFO: Color = Color::from_rgb8(0x5e, 0xc8, 0xd8);
const FALLBACK_SUCCESS: Color = Color::from_rgb8(0x5f, 0xd8, 0x8f);
const FALLBACK_WARNING: Color = Color::from_rgb8(0xf5, 0xc8, 0x60);
const FALLBACK_ERROR: Color = Color::from_rgb8(0xff, 0x6b, 0x6b);
/// Unthemed shadow fallbacks — Glyph dark's exact toast recipe (`0 12px 32px
/// rgba(0,0,0,.4)`).
const FALLBACK_SHADOW_Y: f64 = 12.0;
const FALLBACK_SHADOW_BLUR: f64 = 32.0;
const FALLBACK_SHADOW_ALPHA: f32 = 0.40;

/// Return `color` with its alpha channel replaced by `alpha` (mirrors the
/// per-module helper of the same shape used across `frust-widgets`).
fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// A declarative Glyph toast. See the [module docs](self).
pub struct ToastView {
    message: String,
    variant: ToastVariant,
}

/// Create a toast with the given message (default [`ToastVariant::Plain`]).
pub fn toast(message: impl Into<String>) -> ToastView {
    ToastView {
        message: message.into(),
        variant: ToastVariant::Plain,
    }
}

/// PascalCase alias for [`toast`], matching the widget-fn vocabulary
/// (`Button`/`Image`/…).
#[allow(non_snake_case)]
pub fn Toast(message: impl Into<String>) -> ToastView {
    toast(message)
}

impl ToastView {
    /// Set the status-dot [`ToastVariant`] (default [`ToastVariant::Plain`]).
    pub fn variant(mut self, variant: ToastVariant) -> Self {
        self.variant = variant;
        self
    }
}

/// Build the type-erased message-label view, shared by build/rebuild/
/// teardown so it stays consistent (mirrors `material::chips`' analogous
/// `assist_label_view` helper). Its family comes from the theme's
/// `bodyMedium` role.
fn message_view<State: 'static>(message: String) -> AnyView<State> {
    any::<State, _>(frust::text(message).themed_family(ThemeTextType::BodyMedium))
}

impl<State: 'static> View<State> for ToastView {
    type Element = ToastWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ToastWidget {
        ToastWidget {
            message: frust::authoring::build_child::<State, _>(
                &message_view::<State>(self.message.clone()),
                ctx,
            ),
            message_text: self.message.clone(),
            variant: self.variant,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ToastWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.message != self.message {
            element.message_text = self.message.clone();
            let prev_view = message_view::<State>(prev.message.clone());
            let next_view = message_view::<State>(self.message.clone());
            flags |=
                frust::authoring::rebuild_child(&prev_view, &next_view, &mut element.message, ctx);
        }
        if prev.variant != self.variant {
            element.variant = self.variant;
            flags |= ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut ToastWidget, ctx: &mut BuildCtx<'_>) {
        let view = message_view::<State>(self.message.clone());
        frust::authoring::teardown_child(&view, &mut element.message, ctx);
    }
}

/// The retained widget for a [`ToastView`]. See the [module docs](self).
pub struct ToastWidget {
    message: ChildPod,
    message_text: String,
    variant: ToastVariant,
}

impl ToastWidget {
    /// The status-dot color for `variant`: `Plain`/`Error` resolve directly
    /// from `ColorScheme`; `Info`/`Success`/`Warning` resolve the themed
    /// [`StatusPalette`] extension (falling back to `colors.primary` if a
    /// theme carries none — every shipping baseline attaches one, so this is
    /// only reachable for a hand-built `Theme`).
    fn resolve_dot_color(theme: Option<&Theme>, variant: ToastVariant) -> Color {
        match theme {
            Some(t) => match variant {
                ToastVariant::Plain => t.scheme().primary,
                ToastVariant::Error => t.scheme().error,
                ToastVariant::Info | ToastVariant::Success | ToastVariant::Warning => t
                    .extension::<StatusPalette>()
                    .map(|p| {
                        let c = p.colors(t.brightness);
                        match variant {
                            ToastVariant::Info => c.info,
                            ToastVariant::Success => c.success,
                            ToastVariant::Warning => c.warning,
                            _ => unreachable!(),
                        }
                    })
                    .unwrap_or(t.scheme().primary),
            },
            None => match variant {
                ToastVariant::Plain => FALLBACK_PLAIN,
                ToastVariant::Info => FALLBACK_INFO,
                ToastVariant::Success => FALLBACK_SUCCESS,
                ToastVariant::Warning => FALLBACK_WARNING,
                ToastVariant::Error => FALLBACK_ERROR,
            },
        }
    }

    /// The surface fill: themed `colors.surface_container_highest`, or the
    /// unthemed [`FALLBACK_SURFACE`]. The message row's own color comes from
    /// `TextView`'s default `ThemeTextColor::OnSurface` role (see the
    /// [module docs](self)) — not resolved here.
    fn resolve_surface_color(theme: Option<&Theme>) -> Color {
        match theme {
            Some(t) => t.scheme().surface_container_highest,
            None => FALLBACK_SURFACE,
        }
    }

    /// The `(y_offset, blur_std_dev, color)` shadow triple: themed
    /// `elevation.level4.shadow(brightness)` (Glyph's exact toast recipe), or
    /// the unthemed [`FALLBACK_SHADOW_Y`]/[`FALLBACK_SHADOW_BLUR`]/black-at-
    /// [`FALLBACK_SHADOW_ALPHA`].
    fn resolve_shadow(theme: Option<&Theme>) -> (f64, f64, Color) {
        match theme {
            Some(t) => {
                let shadow = t.elevation.level4.shadow(t.brightness);
                (
                    shadow.y_offset,
                    shadow.blur_std_dev,
                    with_alpha(t.scheme().shadow, shadow.color_alpha),
                )
            }
            None => (
                FALLBACK_SHADOW_Y,
                FALLBACK_SHADOW_BLUR,
                with_alpha(Color::from_rgb8(0, 0, 0), FALLBACK_SHADOW_ALPHA),
            ),
        }
    }
}

impl Widget for ToastWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let inner_max = Size::new(f64::INFINITY, f64::INFINITY);
        let text_size = self
            .message
            .layout_child(ctx, &BoxConstraints::loose(inner_max));
        let content_h = text_size.height.max(DOT_DIAMETER);
        let height = MIN_HEIGHT.max(content_h + PAD_Y * 2.0);
        self.message.set_origin(Point::new(
            PAD_X + DOT_DIAMETER + DOT_GAP,
            (height - text_size.height) / 2.0,
        ));
        let width = PAD_X * 2.0 + DOT_DIAMETER + DOT_GAP + text_size.width;
        bc.constrain(Size::new(width, height))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let radius = theme.map(|t| t.shape.medium).unwrap_or(FALLBACK_RADIUS);
        let size = ctx.size();
        let origin = ctx.origin();
        paint_surface(scene, theme, origin, size, radius);
        let centre = Point::new(
            origin.x + PAD_X + DOT_DIAMETER / 2.0,
            origin.y + size.height / 2.0,
        );
        paint_dot(scene, theme, self.variant, centre);
        self.message.paint_child(ctx, scene);
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_node(Role::Status, |node| {
            node.set_label(self.message_text.as_str());
        });
    }

    frust::authoring::visit_children!(message);
}

/// The toast surface every toast paints (the leaf and the typed card): the
/// level-4 shadow, then the overlay fill, both at `radius`.
fn paint_surface(
    scene: &mut dyn PaintScene,
    theme: Option<&Theme>,
    origin: Point,
    size: Size,
    radius: f64,
) {
    let (shadow_y, shadow_blur, shadow_color) = ToastWidget::resolve_shadow(theme);
    scene.draw_shadow(
        Point::new(origin.x, origin.y + shadow_y),
        size,
        radius,
        shadow_blur,
        shadow_color,
    );
    scene.fill_rounded_rect(
        origin,
        size,
        radius,
        ToastWidget::resolve_surface_color(theme),
    );
}

/// The variant's status dot, centred on `centre`.
fn paint_dot(
    scene: &mut dyn PaintScene,
    theme: Option<&Theme>,
    variant: ToastVariant,
    centre: Point,
) {
    scene.fill_rounded_rect(
        Point::new(centre.x - DOT_DIAMETER / 2.0, centre.y - DOT_DIAMETER / 2.0),
        Size::new(DOT_DIAMETER, DOT_DIAMETER),
        DOT_DIAMETER / 2.0,
        ToastWidget::resolve_dot_color(theme, variant),
    );
}

// ---------------------------------------------------------------------
// ToastHost + queue
// ---------------------------------------------------------------------

/// Push `message` onto a toast request queue (FIFO) — pair with
/// [`toast_host`]'s queue snapshot (see the [module docs](self)). A plain,
/// uncomplicated `push` — the app owns the `Vec<String>` (e.g. a
/// `Component::State` field).
pub fn show(queue: &mut Vec<String>, message: impl Into<String>) {
    queue.push(message.into());
}

/// Enter duration (`durations.base`, exact Glyph source value — see the
/// [module docs](self)).
const ENTER_DURATION: Duration = Duration::from_millis(220);
/// Enter easing (Glyph's `spatial` cubic-bezier, exact source value).
const ENTER_CURVE: Curve = Curve::Cubic(0.34, 1.35, 0.64, 1.0);
/// Exit duration (`durations.fast`, exact Glyph source value).
const EXIT_DURATION: Duration = Duration::from_millis(150);
/// Exit easing (Glyph's `exit` cubic-bezier, exact source value).
const EXIT_CURVE: Curve = Curve::Cubic(0.4, 0.0, 1.0, 1.0);
/// Hold duration: exactly 2.4s (the Glyph source's authored
/// auto-dismiss value).
const HOLD_DURATION: Duration = Duration::from_millis(2400);
/// `reduce_motion`'s collapsed crossfade duration (mirrors
/// `nav::transition::REDUCE_MOTION_DURATION`).
const REDUCE_MOTION_DURATION: Duration = Duration::from_millis(120);
/// The enter slide's starting offset above the resting position, as a
/// fraction of the toast's own height ("from -140%").
/// An original, hand-picked value.
const ENTER_OFFSET_FRACTION: f64 = 1.4;

/// The `(enter, exit)` [`Timing`]s for the current `reduce_motion` state:
/// the authored spatial/exit durations+curves, or both collapsed to
/// [`REDUCE_MOTION_DURATION`] linear (the Details' "toast becomes fast
/// crossfade" rule).
fn resolve_timings(reduce_motion: bool) -> (Timing, Timing) {
    if reduce_motion {
        let t = Timing::Duration(REDUCE_MOTION_DURATION, Curve::Linear);
        (t, t)
    } else {
        (
            Timing::Duration(ENTER_DURATION, ENTER_CURVE),
            Timing::Duration(EXIT_DURATION, EXIT_CURVE),
        )
    }
}

/// A [`Timeline`]'s lifecycle phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToastPhase {
    Enter,
    Hold,
    Exit,
    /// Fully exited; a no-op phase until the next `rebuild` tears it down
    /// and starts the next queued request (see the [module docs](self)).
    Done,
}

/// One toast's enter/hold/exit timeline, shared by both hosts.
struct Timeline {
    phase: ToastPhase,
    /// The active enter/exit progress driver — lazily built the first time
    /// [`Timeline::step`] sees this phase, since `rebuild` (where the toast is
    /// created) has no theme to resolve a [`Timing`] from (only
    /// `LayoutCtx`/`PaintCtx` carry one).
    driver: Option<TransitionDriver>,
    /// Elapsed hold time, accumulated via `FrameTime` differencing (never
    /// `Instant::now()` — `docs/CODE_STANDARDS.md`).
    hold_elapsed: Duration,
    last_time: Option<FrameTime>,
    /// The progress the last step returned; an exit ramps down from it.
    shown: f64,
    exit_from: f64,
}

impl Timeline {
    fn new() -> Self {
        Self {
            phase: ToastPhase::Enter,
            driver: None,
            hold_elapsed: Duration::ZERO,
            last_time: None,
            shown: 0.0,
            exit_from: 1.0,
        }
    }

    /// Whether a step has run (the toast has been painted at all).
    fn started(&self) -> bool {
        self.driver.is_some() || self.phase != ToastPhase::Enter
    }

    /// Start the exit from wherever the toast stands; one never painted
    /// goes straight to [`ToastPhase::Done`].
    fn begin_exit(&mut self) {
        if !matches!(self.phase, ToastPhase::Enter | ToastPhase::Hold) {
            return;
        }
        if !self.started() {
            self.phase = ToastPhase::Done;
            return;
        }
        self.exit_from = self.shown.clamp(0.0, 1.0);
        self.phase = ToastPhase::Exit;
        self.driver = None;
    }

    /// Advance to frame time `now`, returning the shown progress (`0.0`
    /// hidden, `1.0` shown, transiently above under the enter overshoot).
    /// `hold` is the hold limit (`None`: sticky); a `paused` hold accrues
    /// nothing and re-seeds its clock when it resumes.
    fn step(
        &mut self,
        now: FrameTime,
        enter: Timing,
        exit: Timing,
        hold: Option<Duration>,
        paused: bool,
    ) -> f64 {
        let shown = match self.phase {
            ToastPhase::Enter => {
                let adv = self
                    .driver
                    .get_or_insert_with(|| make_driver(enter).0)
                    .advance(now);
                if adv.done {
                    self.phase = ToastPhase::Hold;
                    self.driver = None;
                    self.last_time = Some(now);
                }
                adv.value
            }
            ToastPhase::Hold => {
                match hold {
                    Some(limit) if !paused => {
                        if let Some(last) = self.last_time {
                            self.hold_elapsed += now.saturating_sub(last);
                        }
                        self.last_time = Some(now);
                        if self.hold_elapsed >= limit {
                            self.phase = ToastPhase::Exit;
                            self.driver = None;
                            self.exit_from = 1.0;
                        }
                    }
                    _ => self.last_time = None,
                }
                1.0
            }
            ToastPhase::Exit => {
                let adv = self
                    .driver
                    .get_or_insert_with(|| make_driver(exit).0)
                    .advance(now);
                if adv.done {
                    self.phase = ToastPhase::Done;
                }
                self.exit_from * (1.0 - adv.value.clamp(0.0, 1.0))
            }
            ToastPhase::Done => 0.0,
        };
        self.shown = shown;
        shown
    }
}

/// Paint `pod` (laid out at its rest origin) at `shown` progress: faded and
/// slid `sign`ward by [`ENTER_OFFSET_FRACTION`] of its own height.
fn paint_sliding(
    pod: &mut ChildPod,
    ctx: &mut PaintCtx,
    scene: &mut dyn PaintScene,
    shown: f64,
    sign: f64,
) {
    // The toast's own rect, not the host's full-bleed bounds: the layer and
    // transform cover the toast only.
    let origin = ctx.origin() + pod.origin().to_vec2();
    let size = pod.size();
    let dy = (1.0 - shown) * sign * (ENTER_OFFSET_FRACTION * size.height);
    scene.push_transform(Affine::translate((0.0, dy)));
    scene.push_layer(origin, size, shown.clamp(0.0, 1.0) as f32);
    pod.paint_child(ctx, scene);
    scene.pop_layer();
    scene.pop_transform();
}

/// A currently-playing toast: its content pod plus timeline state.
struct ActiveToast {
    message: String,
    child: ChildPod,
    timeline: Timeline,
}

impl frust::authoring::VisitPods for ActiveToast {
    fn visit_pods(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.child);
    }
}

/// Where [`ToastHostWidget`] positions the active toast within the host's
/// (now full-bleed) bounds. See the [module docs](self)'s Anchoring section.
///
/// Default [`ToastAnchor::BottomCenter`] — the framework's v1 opinionated
/// default, matching most platform toast conventions (Android's `Toast`,
/// Material Snackbar).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ToastAnchor {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    #[default]
    BottomCenter,
    BottomRight,
}

impl ToastAnchor {
    /// Whether `self` anchors to the top edge (`TopLeft`/`TopCenter`/
    /// `TopRight`) rather than the bottom — the axis the enter/exit slide
    /// direction and vertical margin both key off (see the [module
    /// docs](self)'s Anchoring section).
    pub fn is_top(self) -> bool {
        matches!(
            self,
            ToastAnchor::TopLeft | ToastAnchor::TopCenter | ToastAnchor::TopRight
        )
    }
}

/// Margin from the anchored edge(s), in logical px — matches the glyph
/// catalog's earlier top margin (`lib.rs`'s `EdgeInsets { top: 10.0,
/// .. }` wrapper this host-side anchoring supersedes). An original,
/// hand-picked value, additionally widened by [`frust::authoring::WindowInsets::padding`] on
/// the anchored edges (see the [module docs](self)'s Anchoring section).
const EDGE_MARGIN: f64 = 10.0;

/// Resolve the active toast's origin within the host's `host_size`, per
/// `anchor`, [`EDGE_MARGIN`], and the window's safe-area `insets` on the
/// anchored edges — additive with the margin (not `max`), so e.g. a
/// bottom-anchored toast's rest position sits `EDGE_MARGIN + insets.bottom`
/// above the host's bottom edge.
fn anchor_origin(
    anchor: ToastAnchor,
    host_size: Size,
    toast_size: Size,
    insets: WindowEdgeInsets,
) -> Point {
    let x = match anchor {
        ToastAnchor::TopLeft | ToastAnchor::BottomLeft => EDGE_MARGIN + insets.left,
        ToastAnchor::TopCenter | ToastAnchor::BottomCenter => {
            (host_size.width - toast_size.width) / 2.0
        }
        ToastAnchor::TopRight | ToastAnchor::BottomRight => {
            host_size.width - EDGE_MARGIN - insets.right - toast_size.width
        }
    };
    let y = if anchor.is_top() {
        EDGE_MARGIN + insets.top
    } else {
        host_size.height - EDGE_MARGIN - insets.bottom - toast_size.height
    };
    Point::new(x, y)
}

/// A declarative toast-request queue snapshot. See the [module docs](self).
pub struct ToastHostView {
    pending: Vec<String>,
    anchor: ToastAnchor,
}

/// Create a toast host reading `pending` (the app's FIFO request log — see
/// [`show`]) as this rebuild's snapshot, anchored [`ToastAnchor::BottomCenter`]
/// by default — see [`ToastHostView::anchor`].
pub fn toast_host(pending: impl Into<Vec<String>>) -> ToastHostView {
    ToastHostView {
        pending: pending.into(),
        anchor: ToastAnchor::default(),
    }
}

impl ToastHostView {
    /// Set the host's [`ToastAnchor`] (default [`ToastAnchor::BottomCenter`]).
    pub fn anchor(mut self, anchor: ToastAnchor) -> Self {
        self.anchor = anchor;
        self
    }
}

/// PascalCase alias for [`toast_host`], matching the widget-fn vocabulary
/// (`Button`/`Image`/…).
#[allow(non_snake_case)]
pub fn ToastHost(pending: impl Into<Vec<String>>) -> ToastHostView {
    toast_host(pending)
}

impl<State: 'static> View<State> for ToastHostView {
    type Element = ToastHostWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ToastHostWidget {
        let mut widget = ToastHostWidget {
            queue: self.pending.clone(),
            next_index: 0,
            active: None,
            anchor: self.anchor,
        };
        let _ = widget.maybe_advance_queue::<State>(ctx);
        widget
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ToastHostWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.queue = self.pending.clone();
        element.next_index = element.next_index.min(element.queue.len());
        let anchor_changed = prev.anchor != self.anchor;
        element.anchor = self.anchor;
        let structural_change = element.maybe_advance_queue::<State>(ctx);
        // The active child's own paint-driven animation covers redraw needs
        // when nothing structural happened, so this reports plain PAINT in
        // that case — cheap, and correct (never under-reports). Either an
        // anchor swap (repositions the toast) or a structural queue change
        // (a new child pod was built or the active one torn down — a fresh/
        // absent pod has never been laid out, so it MUST be relaid-out this
        // frame, not just repainted; see the module's diagnosis) additionally
        // forces LAYOUT (the host's own layout resolves the anchored origin,
        // not paint).
        if anchor_changed || structural_change {
            ChangeFlags::LAYOUT | ChangeFlags::PAINT
        } else {
            ChangeFlags::PAINT
        }
    }

    fn teardown(&self, element: &mut ToastHostWidget, ctx: &mut BuildCtx<'_>) {
        if let Some(active) = element.active.take() {
            let view = any::<State, _>(toast(active.message));
            let mut pod = active.child;
            frust::authoring::teardown_child(&view, &mut pod, ctx);
        }
    }
}

/// The retained widget for a [`ToastHostView`]. See the [module docs](self).
pub struct ToastHostWidget {
    /// The last-seen full request queue (a growing FIFO log — see the
    /// [module docs](self)'s Known v1 limitation).
    queue: Vec<String>,
    /// Index of the next not-yet-started request in `queue`.
    next_index: usize,
    active: Option<ActiveToast>,
    /// Where the active toast is positioned within the (full-bleed) host —
    /// see the [module docs](self)'s Anchoring section.
    anchor: ToastAnchor,
}

impl ToastHostWidget {
    /// If the current `active` toast is [`ToastPhase::Done`], tear it down
    /// and advance `next_index`; then, if nothing is active and a next
    /// request exists, start it. Building/tearing down a [`ChildPod`] needs
    /// a [`BuildCtx`], so this only ever runs from `build`/`rebuild` — see
    /// the [module docs](self).
    ///
    /// Returns whether the active toast was **structurally** changed — a new
    /// child pod was built and/or the previous one torn down — as opposed to
    /// the common case where the existing pod just keeps playing. A caller
    /// (`rebuild`) MUST fold a `true` return into `ChangeFlags::LAYOUT`: a
    /// freshly built pod has never been laid out, so `Widget::layout` MUST
    /// run this frame, not just `paint` (a structural child change is a
    /// layout-affecting event per the widget contract, not a paint-only one
    /// — the mobile layout-skip gate honors under-reported flags literally,
    /// see the module's diagnosis doc comment).
    fn maybe_advance_queue<State: 'static>(&mut self, ctx: &mut BuildCtx<'_>) -> bool {
        let mut structural_change = false;
        if matches!(
            self.active.as_ref().map(|a| a.timeline.phase),
            Some(ToastPhase::Done)
        ) {
            let active = self.active.take().expect("checked Some above");
            let view = any::<State, _>(toast(active.message));
            let mut pod = active.child;
            frust::authoring::teardown_child(&view, &mut pod, ctx);
            self.next_index += 1;
            structural_change = true;
        }
        if self.active.is_none()
            && let Some(message) = self.queue.get(self.next_index).cloned()
        {
            let child = frust::authoring::build_child::<State, _>(
                &any::<State, _>(toast(message.clone())),
                ctx,
            );
            self.active = Some(ActiveToast {
                message,
                child,
                timeline: Timeline::new(),
            });
            structural_change = true;
        }
        structural_change
    }

    /// Advance the active toast's phase machine to frame time `now`,
    /// returning the shown-progress to paint at (`0.0` hidden, `1.0` fully
    /// shown — transiently `> 1.0` mid-enter under the spatial easing's
    /// overshoot), or `None` if nothing is active. Mutates `self.active`'s
    /// phase/driver/hold_elapsed in place.
    ///
    /// Factored out of `paint` so the full enter→hold→exit timeline is
    /// drivable with synthetic [`FrameTime`]s in a unit test — a bare
    /// `PaintCtx` can't be constructed at an arbitrary frame time outside
    /// `frust-core` (mirrors `LoadingIndicatorWidget::step`'s rationale).
    fn advance(&mut self, now: FrameTime, enter: Timing, exit: Timing) -> Option<f64> {
        let active = self.active.as_mut()?;
        Some(
            active
                .timeline
                .step(now, enter, exit, Some(HOLD_DURATION), false),
        )
    }
}

impl Widget for ToastHostWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Lay out the active toast (if any) at its own natural size first —
        // needed both to size an unbounded host axis (below) and to position
        // it per anchor. `bc.loosen()` mirrors the old direct pass-through
        // (this host's incoming `bc` is already loose — `Stack` loosens its
        // children — but loosening explicitly keeps the toast's own sizing
        // independent of the host's now-larger, full-bleed `bc`).
        let toast_size = match &mut self.active {
            Some(active) if !matches!(active.timeline.phase, ToastPhase::Done) => {
                Some(active.child.layout_child(ctx, &bc.loosen()))
            }
            _ => None,
        };

        // Full-bleed: fill each bounded axis (the common case — Stack hands
        // down the surrounding page's finite size) so the host spans the
        // whole overlay region; shrink-wrap an unbounded axis to the active
        // toast's own size instead (Align's Flutter-parity per-axis rule —
        // `align.rs`'s module docs), or to zero while idle.
        let natural = toast_size.unwrap_or(Size::ZERO);
        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            natural.width
        };
        let height = if bc.max().height.is_finite() {
            bc.max().height
        } else {
            natural.height
        };
        let size = bc.constrain(Size::new(width, height));

        if let (Some(active), Some(toast_size)) = (&mut self.active, toast_size) {
            let insets = ctx.window_insets().padding();
            let origin = anchor_origin(self.anchor, size, toast_size, insets);
            active.child.set_origin(origin);
        }

        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let reduce_motion = theme.map(|t| t.motion.reduce_motion).unwrap_or(false);
        let (enter, exit) = resolve_timings(reduce_motion);
        let now = ctx.frame_time();
        // Bottom anchors rise from below (a positive slide offset settling to
        // zero); top anchors keep the pre-existing drop-from-above motion
        // (negative offset) — see the [module docs](self)'s Anchoring section.
        let sign = if self.anchor.is_top() { -1.0 } else { 1.0 };

        if let Some(shown) = self.advance(now, enter, exit) {
            let phase = self.active.as_ref().map(|a| a.timeline.phase);
            let done = matches!(phase, Some(ToastPhase::Done));
            if !done && let Some(active) = &mut self.active {
                paint_sliding(&mut active.child, ctx, scene, shown, sign);
            }
            // Kept active (even once `Done`) until the next `rebuild` tears it
            // down — one more frame ensures that rebuild actually runs (see
            // the [module docs](self)). Enter/Exit are genuine transitions
            // (a user-visible endpoint driven by `TransitionDriver`) and
            // request the unpaced class every vsync, like the one-frame
            // tear-down poke past `Done`; Hold's only need is elapsed-time
            // bookkeeping toward `HOLD_DURATION`, so it paces instead — the
            // mobile frame gate throttles it to `cosmetic_loop_rate`
            // (`docs/CODE_STANDARDS.md`'s perpetual-decorative-loop rule; a
            // fixed-length hold isn't perpetual, but the same
            // paint-doesn't-need-full-rate reasoning applies since nothing
            // visible changes frame-to-frame during it).
            if matches!(phase, Some(ToastPhase::Hold)) {
                ctx.request_frame_paced();
            } else {
                ctx.request_frame();
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(active) = &self.active
            && !matches!(active.timeline.phase, ToastPhase::Done)
        {
            active.child.semantics_child(ctx);
        }
    }

    frust::authoring::visit_children!(active);
}

// ---------------------------------------------------------------------
// Typed toasts: ToastSpec (the card) + toast_host_with
// ---------------------------------------------------------------------

/// Why a [`ToastSpec`] left, reported once through [`ToastSpec::on_dismiss`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastDismiss {
    /// Its hold ran out.
    Timeout,
    /// An action was pressed (without [`ToastSpec::keep_open_on_action`]).
    Action,
    /// The close affordance was pressed, or Escape inside the card.
    User,
    /// Newer toasts pushed it past [`GlyphToastHostView::max_visible`].
    Replaced,
}

/// At most this many [`ToastSpec::action`]s; a further one is dropped.
const MAX_ACTIONS: usize = 3;
/// Card metrics, this widget's own (no Glyph shape or spacing token carries
/// them): radius, padding (vertical, horizontal) and the gap between sections.
const CARD_RADIUS: f64 = 12.0;
const CARD_PAD_Y: f64 = 12.0;
const CARD_PAD_X: f64 = 14.0;
const CARD_GAP: f64 = 10.0;
/// Gap between the title and the message under it.
const TITLE_GAP: f64 = 2.0;
/// The body's inset box: padding (vertical, horizontal) and radius.
const BODY_PAD_Y: f64 = 8.0;
const BODY_PAD_X: f64 = 10.0;
const BODY_RADIUS: f64 = 8.0;
/// Action buttons: height, radius, horizontal padding, gap between them.
const BUTTON_HEIGHT: f64 = 36.0;
const BUTTON_RADIUS: f64 = 8.0;
const BUTTON_PAD_X: f64 = 14.0;
const BUTTON_GAP: f64 = 8.0;
/// The close affordance's square hit target and its gap to the text.
const CLOSE_SIZE: f64 = 28.0;
const CLOSE_GAP: f64 = 8.0;
/// Half-span and stroke width of the close cross.
const CLOSE_ARM: f64 = 5.0;
const CLOSE_STROKE: f64 = 1.5;
/// The outlined button's border and the keyboard focus ring.
const OUTLINE_WIDTH: f64 = 1.0;
const RING_WIDTH: f64 = 1.5;
/// Hover and press washes over a button's ink.
const HOVER_WASH_ALPHA: f32 = 0.08;
const PRESS_WASH_ALPHA: f32 = 0.14;
/// Gap between stacked cards (the theme carries no spacing token).
const STACK_GAP: f64 = 10.0;
/// The `hits` slot the close affordance reports.
const CLOSE_SLOT: usize = usize::MAX;

/// Unthemed fallbacks (Glyph dark): `on_primary`, `outline`, `on_surface`,
/// `on_surface_variant`, and the body box's `surface_container`.
const FALLBACK_ON_PRIMARY: Color = Color::from_rgb8(0x24, 0x1a, 0x04);
const FALLBACK_OUTLINE: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);
const FALLBACK_INK: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);
const FALLBACK_MUTED: Color = Color::from_rgb8(0xa3, 0x9c, 0x88);
const FALLBACK_INSET: Color = Color::from_rgb8(0x16, 0x1a, 0x23);

/// The card's resolved colours.
#[derive(Clone, Copy)]
struct CardPalette {
    accent: Color,
    on_accent: Color,
    outline: Color,
    ink: Color,
    muted: Color,
    inset: Color,
}

fn card_palette(theme: Option<&Theme>) -> CardPalette {
    match theme {
        Some(t) => {
            let s = t.scheme();
            CardPalette {
                accent: s.primary,
                on_accent: s.on_primary,
                outline: s.outline,
                ink: s.on_surface,
                muted: s.on_surface_variant,
                inset: s.surface_container,
            }
        }
        None => CardPalette {
            accent: FALLBACK_PLAIN,
            on_accent: FALLBACK_ON_PRIMARY,
            outline: FALLBACK_OUTLINE,
            ink: FALLBACK_INK,
            muted: FALLBACK_MUTED,
            inset: FALLBACK_INSET,
        },
    }
}

/// Stroke a rounded rect of `width` wholly inside `origin`/`size`.
fn stroke_round_rect(
    scene: &mut dyn PaintScene,
    origin: Point,
    size: Size,
    width: f64,
    color: Color,
) {
    let half = width / 2.0;
    let rr = RoundedRect::new(
        half,
        half,
        size.width - half,
        size.height - half,
        (BUTTON_RADIUS - half).max(0.0),
    );
    scene.stroke_path(origin, &rr.to_path(0.1), width, &Brush::Solid(color));
}

/// A view-held press callback.
type OnPress<State> = Rc<dyn Fn(&mut State)>;

/// One labelled action of a [`ToastSpec`].
struct SpecAction<State: 'static> {
    label: String,
    on_press: OnPress<State>,
}

/// One typed toast for [`toast_host_with`]. See the [module docs](self).
///
/// It is also a [`View`]: placed on its own it draws the card, whose actions
/// and close still report through `on_dismiss`; nothing times it there.
pub struct ToastSpec<State: 'static> {
    message: String,
    title: Option<String>,
    body: Option<AnyView<State>>,
    variant: ToastVariant,
    duration: Duration,
    sticky: bool,
    actions: Vec<SpecAction<State>>,
    primary: Option<SpecAction<State>>,
    keep_open: bool,
    dismissible: Option<bool>,
    id: Option<String>,
    on_dismiss: Option<TypedArgCallback<State, ToastDismiss>>,
}

/// Create a typed toast showing `message`: [`ToastVariant::Plain`], timed
/// (2.4 s), no actions.
pub fn toast_spec<State: 'static>(message: impl Into<String>) -> ToastSpec<State> {
    ToastSpec {
        message: message.into(),
        title: None,
        body: None,
        variant: ToastVariant::Plain,
        duration: HOLD_DURATION,
        sticky: false,
        actions: Vec::new(),
        primary: None,
        keep_open: false,
        dismissible: None,
        id: None,
        on_dismiss: None,
    }
}

impl<State: 'static> ToastSpec<State> {
    /// A title above the message, which then reads muted.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Any view, drawn in an inset box under the title and message.
    pub fn body(mut self, body: impl View<State>) -> Self {
        self.body = Some(AnyView::new(body));
        self
    }

    /// The status dot's colour; `Error` and `Warning` also make the card an
    /// alert for assistive technology.
    pub fn variant(mut self, variant: ToastVariant) -> Self {
        self.variant = variant;
        self
    }

    /// How long the toast holds once it has entered (default 2.4 s).
    /// [`sticky`](Self::sticky) wins over it.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Never time out: the toast stays until an action, the close
    /// affordance or the app dismisses it. Makes it dismissible by default.
    pub fn sticky(mut self) -> Self {
        self.sticky = true;
        self
    }

    /// An outlined action button (up to three; a fourth is dropped). A press
    /// runs `on_press`, then dismisses with [`ToastDismiss::Action`] unless
    /// [`keep_open_on_action`](Self::keep_open_on_action).
    pub fn action(
        mut self,
        label: impl Into<String>,
        on_press: impl Fn(&mut State) + 'static,
    ) -> Self {
        if self.actions.len() < MAX_ACTIONS {
            self.actions.push(SpecAction {
                label: label.into(),
                on_press: Rc::new(on_press),
            });
        }
        self
    }

    /// Like [`action`](Self::action), drawn filled in the accent colour after
    /// the outlined ones. At most one: a second call replaces the first.
    pub fn primary_action(
        mut self,
        label: impl Into<String>,
        on_press: impl Fn(&mut State) + 'static,
    ) -> Self {
        self.primary = Some(SpecAction {
            label: label.into(),
            on_press: Rc::new(on_press),
        });
        self
    }

    /// Keep the toast up after an action press.
    pub fn keep_open_on_action(mut self) -> Self {
        self.keep_open = true;
        self
    }

    /// Whether the title row carries a 28 px close affordance (and Escape
    /// dismisses). Defaults to [`sticky`](Self::sticky).
    ///
    /// A sticky toast with `dismissible(false)` and no actions has no way to
    /// leave on its own: it stays until the app removes it from its list.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = Some(dismissible);
        self
    }

    /// A stable identity: a rebuild with the same id keeps the toast's
    /// timer and pod.
    ///
    /// Without an id a toast is identified by its text (title and message),
    /// so a toast whose text changes, such as a progress message, is a new
    /// toast on every change and restarts its enter and timer. Give it an id
    /// to keep it in place while the text updates.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Called once when the toast is dismissed, with why; remove the entry
    /// from the host's list here.
    pub fn on_dismiss(mut self, on_dismiss: impl Fn(&mut State, ToastDismiss) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(on_dismiss));
        self
    }

    fn hold(&self) -> Option<Duration> {
        (!self.sticky).then_some(self.duration)
    }

    fn is_dismissible(&self) -> bool {
        self.dismissible.unwrap_or(self.sticky)
    }

    fn title_label(&self) -> Option<TextView> {
        self.title.as_ref().map(|t| {
            frust::text(t.clone())
                .themed_family(ThemeTextType::TitleSmall)
                .weight(FontWeight::MEDIUM)
        })
    }

    fn message_label(&self) -> TextView {
        let role = if self.title.is_some() {
            ThemeTextColor::OnSurfaceVariant
        } else {
            ThemeTextColor::OnSurface
        };
        frust::text(self.message.clone())
            .themed_family(ThemeTextType::BodyMedium)
            .themed_role(role)
    }

    /// The outlined actions, then the primary; slot `i` is position `i`.
    fn all_actions(&self) -> impl Iterator<Item = (&SpecAction<State>, bool)> {
        let outlined = self.actions.iter().map(|a| (a, false));
        outlined.chain(self.primary.iter().map(|a| (a, true)))
    }

    fn button_views(&self, hits: &Rc<Cell<Option<usize>>>) -> Vec<ToastButtonView<State>> {
        self.all_actions()
            .enumerate()
            .map(|(slot, (action, primary))| ToastButtonView {
                kind: if primary {
                    ButtonKind::Filled
                } else {
                    ButtonKind::Outlined
                },
                label: action.label.clone(),
                slot,
                hits: hits.clone(),
                _state: PhantomData,
            })
            .collect()
    }

    fn close_view(&self, hits: &Rc<Cell<Option<usize>>>) -> Option<ToastButtonView<State>> {
        self.is_dismissible().then(|| ToastButtonView {
            kind: ButtonKind::Close,
            label: "Dismiss".to_string(),
            slot: CLOSE_SLOT,
            hits: hits.clone(),
            _state: PhantomData,
        })
    }

    /// Install every typed callback on `card` (closures are not comparable).
    fn install_callbacks(&self, card: &mut ToastCardWidget) {
        card.callbacks = self
            .all_actions()
            .map(|(a, _)| erase_callback(&a.on_press))
            .collect();
        card.on_dismiss = self.on_dismiss.as_ref().map(erase_callback_arg);
        card.keep_open = self.keep_open;
        card.dismissible = self.is_dismissible();
    }
}

impl<State: 'static> View<State> for ToastSpec<State> {
    type Element = ToastCardWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ToastCardWidget {
        let hits = Rc::new(Cell::new(None));
        let mut card = ToastCardWidget {
            variant: self.variant,
            title: self.title_label().map(|v| build_child::<State, _>(&v, ctx)),
            title_text: self.title.clone().unwrap_or_default(),
            message: build_child::<State, _>(&self.message_label(), ctx),
            message_text: self.message.clone(),
            body: self.body.as_ref().map(|b| build_child(b, ctx)),
            buttons: self
                .button_views(&hits)
                .iter()
                .map(|v| build_child(v, ctx))
                .collect(),
            close: self.close_view(&hits).map(|v| build_child(&v, ctx)),
            hits,
            callbacks: Vec::new(),
            on_dismiss: None,
            keep_open: false,
            dismissible: false,
            dismissed: None,
            owed: None,
            reported: false,
            hovered: false,
            dot_centre: Point::ZERO,
            body_box: None,
        };
        self.install_callbacks(&mut card);
        card
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ToastCardWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.variant != self.variant {
            element.variant = self.variant;
            flags |= ChangeFlags::PAINT;
        }
        flags |= reconcile_view_slot::<State, TextView>(
            prev.title_label().as_ref(),
            self.title_label().as_ref(),
            &mut element.title,
            ctx,
        );
        element.title_text = self.title.clone().unwrap_or_default();
        flags |= rebuild_child::<State, _>(
            &prev.message_label(),
            &self.message_label(),
            &mut element.message,
            ctx,
        );
        element.message_text = self.message.clone();
        flags |= reconcile_view_slot(
            prev.body.as_ref(),
            self.body.as_ref(),
            &mut element.body,
            ctx,
        );

        let hits = element.hits.clone();
        let (before, after) = (prev.button_views(&hits), self.button_views(&hits));
        let same_actions = before.len() == after.len()
            && element.buttons.len() == before.len()
            && before
                .iter()
                .zip(&after)
                .all(|(p, n)| p.label == n.label && p.kind == n.kind);
        if same_actions {
            for ((p, n), pod) in before.iter().zip(&after).zip(&mut element.buttons) {
                flags |= rebuild_child(p, n, pod, ctx);
            }
        } else {
            // A changed count, label or primary flag rebuilds every button,
            // so no held press, hover or recorded activation survives onto a
            // different action.
            for (p, pod) in before.iter().zip(&mut element.buttons) {
                teardown_child(p, pod, ctx);
            }
            element.buttons = after.iter().map(|v| build_child(v, ctx)).collect();
            hits.set(None);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags |= reconcile_view_slot(
            prev.close_view(&hits).as_ref(),
            self.close_view(&hits).as_ref(),
            &mut element.close,
            ctx,
        );
        self.install_callbacks(element);
        flags
    }

    fn teardown(&self, element: &mut ToastCardWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(v), Some(p)) = (self.title_label(), element.title.as_mut()) {
            teardown_child::<State, _>(&v, p, ctx);
        }
        teardown_child::<State, _>(&self.message_label(), &mut element.message, ctx);
        if let (Some(v), Some(p)) = (self.body.as_ref(), element.body.as_mut()) {
            teardown_child(v, p, ctx);
        }
        let hits = element.hits.clone();
        for (v, p) in self.button_views(&hits).iter().zip(&mut element.buttons) {
            teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (self.close_view(&hits), element.close.as_mut()) {
            teardown_child(&v, p, ctx);
        }
    }
}

/// The retained card a [`ToastSpec`] builds. See the [module docs](self).
pub struct ToastCardWidget {
    variant: ToastVariant,
    title: Option<ChildPod>,
    title_text: String,
    message: ChildPod,
    message_text: String,
    body: Option<ChildPod>,
    buttons: Vec<ChildPod>,
    close: Option<ChildPod>,
    /// The slot a button activated this dispatch, set by the button itself.
    hits: Rc<Cell<Option<usize>>>,
    callbacks: Vec<ErasedCallback>,
    on_dismiss: Option<ErasedArgCallback<ToastDismiss>>,
    keep_open: bool,
    dismissible: bool,
    /// A dismissal this card's own input made, for the host to collect.
    dismissed: Option<ToastDismiss>,
    /// A dismissal the host decided (timeout, replace), reported at the
    /// next `Housekeeping` broadcast, where state is in scope.
    owed: Option<ToastDismiss>,
    /// `on_dismiss` has run; it never runs twice.
    reported: bool,
    hovered: bool,
    dot_centre: Point,
    body_box: Option<Rect>,
}

impl ToastCardWidget {
    /// The input-taking pods, topmost first.
    fn input_pods(&mut self) -> Vec<&mut ChildPod> {
        let mut pods: Vec<&mut ChildPod> = Vec::new();
        pods.extend(self.close.as_mut());
        pods.extend(self.buttons.iter_mut().rev());
        pods.extend(self.body.as_mut());
        pods
    }

    /// Route a non-broadcast event into the input pods.
    fn route(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let mut pods = self.input_pods();
        retire_stale_focus_links(pods.iter_mut().map(|p| &mut **p));
        if event.is_focus_routed() {
            return match pods.into_iter().find(|p| p.holds_live_focus()) {
                Some(pod) => pod.event_child(ctx, event),
                None => EventResult::Ignored,
            };
        }
        if let Some(i) = pods.iter().position(|p| p.is_active()) {
            return route_event_single(&mut *pods[i], ctx, event);
        }
        let pos = event.position();
        let mut result = EventResult::Ignored;
        let mut claimant = None;
        for (i, pod) in pods.iter_mut().enumerate() {
            if !pod.contains(pos) {
                continue;
            }
            let (r, claimed) = event_child_reporting_claim(pod, ctx, event);
            if claimed {
                claimant = Some(i);
            }
            if r == EventResult::Handled {
                result = r;
                break;
            }
        }
        if let Some(k) = claimant {
            for (i, pod) in pods.iter_mut().enumerate() {
                if i != k && pod.is_focused() {
                    pod.set_focused(false);
                }
            }
        }
        result
    }

    /// Act on a button activation recorded during the last dispatch.
    fn take_hit(&mut self, ctx: &mut EventCtx) -> bool {
        let Some(slot) = self.hits.take() else {
            return false;
        };
        if !self.reported {
            if slot == CLOSE_SLOT {
                self.dismiss(ctx, ToastDismiss::User);
            } else if let Some(callback) = self.callbacks.get_mut(slot) {
                callback(ctx);
                if !self.keep_open {
                    self.dismiss(ctx, ToastDismiss::Action);
                }
            }
        }
        ctx.request_redraw();
        true
    }

    fn dismiss(&mut self, ctx: &mut EventCtx, why: ToastDismiss) {
        if self.reported {
            return;
        }
        self.reported = true;
        self.owed = None;
        self.dismissed = Some(why);
        if let Some(on_dismiss) = self.on_dismiss.as_mut() {
            on_dismiss(ctx, why);
        }
        ctx.request_redraw();
    }

    /// Owe `why` for the next `Housekeeping`, unless already reported.
    fn owe(&mut self, why: ToastDismiss) {
        if !self.reported && self.owed.is_none() {
            self.owed = Some(why);
        }
    }

    fn pointer(&mut self, ctx: &mut EventCtx, phase: PointerPhase, pos: Point) -> EventResult {
        let inside = Rect::from_origin_size(Point::ZERO, ctx.size()).contains(pos);
        if phase == PointerPhase::Move {
            // Claimed after the buttons had theirs: a fallback for the card.
            if inside {
                ctx.claim_hover();
            }
            if inside != self.hovered {
                self.hovered = inside;
                ctx.request_redraw();
            }
        }
        // The card is opaque to input; only outside it does input pass on.
        if inside {
            EventResult::Handled
        } else {
            EventResult::Ignored
        }
    }
}

fn is_escape(key: &KeyEvent) -> bool {
    key.key == Key::Named(NamedKey::Escape) && !key.repeat
}

impl Widget for ToastCardWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let max_w = bc.max().width;
        let fixed = max_w.is_finite() && bc.min().width >= max_w;
        let inner_max = (max_w - 2.0 * CARD_PAD_X).max(0.0);
        let lead = DOT_DIAMETER + DOT_GAP;
        let close_w = if self.close.is_some() {
            CLOSE_SIZE + CLOSE_GAP
        } else {
            0.0
        };
        let text_max = (inner_max - lead - close_w).max(0.0);
        let text_bc = BoxConstraints::loose(Size::new(text_max, f64::INFINITY));
        let title = self.title.as_mut().map(|p| p.layout_child(ctx, &text_bc));
        let message = self.message.layout_child(ctx, &text_bc);
        if let Some(close) = self.close.as_mut() {
            close.layout_child(
                ctx,
                &BoxConstraints::tight(Size::new(CLOSE_SIZE, CLOSE_SIZE)),
            );
        }
        let body_max = (inner_max - 2.0 * BODY_PAD_X).max(0.0);
        let body_bc = BoxConstraints::loose(Size::new(body_max, f64::INFINITY));
        let body = self.body.as_mut().map(|p| p.layout_child(ctx, &body_bc));
        let button_bc = BoxConstraints::new(
            Size::new(0.0, BUTTON_HEIGHT),
            Size::new(inner_max, BUTTON_HEIGHT),
        );
        let buttons: Vec<Size> = self
            .buttons
            .iter_mut()
            .map(|p| p.layout_child(ctx, &button_bc))
            .collect();

        let first_h = title.unwrap_or(message).height;
        let close_h = if self.close.is_some() {
            CLOSE_SIZE
        } else {
            0.0
        };
        let row_h = first_h.max(DOT_DIAMETER).max(close_h);
        let text_w = title.map_or(0.0, |t| t.width).max(message.width);
        let gaps = BUTTON_GAP * buttons.len().saturating_sub(1) as f64;
        let row_w = buttons.iter().map(|s| s.width).sum::<f64>() + gaps;
        let natural = (lead + text_w + close_w)
            .max(body.map_or(0.0, |b| b.width + 2.0 * BODY_PAD_X))
            .max(row_w);
        let inner_w = if fixed {
            inner_max
        } else {
            natural.min(inner_max)
        };

        let text_x = CARD_PAD_X + lead;
        let mut y = CARD_PAD_Y;
        self.dot_centre = Point::new(CARD_PAD_X + DOT_DIAMETER / 2.0, y + row_h / 2.0);
        if let Some(close) = self.close.as_mut() {
            let x = CARD_PAD_X + inner_w - CLOSE_SIZE;
            close.set_origin(Point::new(x, y + (row_h - CLOSE_SIZE) / 2.0));
        }
        match (self.title.as_mut(), title) {
            (Some(pod), Some(t)) => {
                pod.set_origin(Point::new(text_x, y + (row_h - t.height) / 2.0));
                self.message
                    .set_origin(Point::new(text_x, y + row_h + TITLE_GAP));
                y += row_h + TITLE_GAP + message.height;
            }
            _ => {
                let my = y + (row_h - message.height) / 2.0;
                self.message.set_origin(Point::new(text_x, my));
                y += row_h;
            }
        }
        self.body_box = None;
        if let (Some(pod), Some(b)) = (self.body.as_mut(), body) {
            y += CARD_GAP;
            let r = Rect::new(
                CARD_PAD_X,
                y,
                CARD_PAD_X + inner_w,
                y + b.height + 2.0 * BODY_PAD_Y,
            );
            pod.set_origin(Point::new(CARD_PAD_X + BODY_PAD_X, y + BODY_PAD_Y));
            self.body_box = Some(r);
            y = r.y1;
        }
        // Buttons in greedy rows, each row right-aligned.
        let mut start = 0;
        if !buttons.is_empty() {
            y += CARD_GAP;
        }
        while start < buttons.len() {
            let mut end = start;
            let mut w = 0.0;
            while end < buttons.len() {
                let add = buttons[end].width + if end > start { BUTTON_GAP } else { 0.0 };
                if end > start && w + add > inner_w {
                    break;
                }
                w += add;
                end += 1;
            }
            let mut x = CARD_PAD_X + inner_w - w;
            for (pod, size) in self.buttons[start..end]
                .iter_mut()
                .zip(&buttons[start..end])
            {
                pod.set_origin(Point::new(x, y));
                x += size.width + BUTTON_GAP;
            }
            y += BUTTON_HEIGHT;
            if end < buttons.len() {
                y += BUTTON_GAP;
            }
            start = end;
        }
        y += CARD_PAD_Y;
        bc.constrain(Size::new(inner_w + 2.0 * CARD_PAD_X, y.max(MIN_HEIGHT)))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // The hover link is authoritative: the pointer may have left unseen.
        self.hovered = ctx.is_hovered();
        let theme = Theme::from_paint_ctx(ctx);
        let (origin, size) = (ctx.origin(), ctx.size());
        paint_surface(scene, theme, origin, size, CARD_RADIUS);
        paint_dot(
            scene,
            theme,
            self.variant,
            origin + self.dot_centre.to_vec2(),
        );
        if let Some(r) = self.body_box {
            let at = origin + Vec2::new(r.x0, r.y0);
            scene.fill_rounded_rect(at, r.size(), BODY_RADIUS, card_palette(theme).inset);
        }
        let pods = self.title.iter_mut().chain([&mut self.message]);
        let pods = pods.chain(self.body.iter_mut()).chain(&mut self.buttons);
        for pod in pods.chain(self.close.iter_mut()) {
            pod.paint_child(ctx, scene);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            if matches!(event, InputEvent::Housekeeping)
                && let Some(why) = self.owed.take()
                && !self.reported
            {
                self.reported = true;
                if let Some(on_dismiss) = self.on_dismiss.as_mut() {
                    on_dismiss(ctx, why);
                }
            }
            for pod in self.input_pods() {
                route_event_single(pod, ctx, event);
            }
            self.take_hit(ctx);
            return EventResult::Ignored;
        }
        let result = self.route(ctx, event);
        if self.take_hit(ctx) {
            return EventResult::Handled;
        }
        if result == EventResult::Handled {
            return result;
        }
        match event {
            InputEvent::Key(key) if is_escape(key) && self.dismissible && !self.reported => {
                self.dismiss(ctx, ToastDismiss::User);
                EventResult::Handled
            }
            InputEvent::Pointer(p) => self.pointer(ctx, p.phase, p.position),
            _ => result,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let role = match self.variant {
            ToastVariant::Error | ToastVariant::Warning => Role::Alert,
            _ => Role::Status,
        };
        ctx.push_container(
            role,
            |node| {
                if self.title_text.is_empty() {
                    node.set_label(self.message_text.as_str());
                } else {
                    node.set_label(self.title_text.as_str());
                    node.set_description(self.message_text.as_str());
                }
            },
            |ctx| self.visit_focus_children(&mut |pod| pod.semantics_child(ctx)),
        );
    }

    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        let pods = self.body.iter().chain(&self.buttons);
        pods.chain(self.close.iter()).for_each(visitor);
    }

    frust::authoring::visit_children!(title, message, body, buttons, close);
}

/// What a card button draws: the filled primary, an outlined action, or the
/// close cross.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ButtonKind {
    Filled,
    Outlined,
    Close,
}

/// One card button; it only records its `slot` in `hits`, and the card runs
/// the callback (see [`ToastCardWidget::take_hit`]).
struct ToastButtonView<State: 'static> {
    kind: ButtonKind,
    label: String,
    slot: usize,
    hits: Rc<Cell<Option<usize>>>,
    _state: PhantomData<fn(&mut State)>,
}

fn button_label(kind: ButtonKind, label: &str) -> Option<TextView> {
    let role = match kind {
        ButtonKind::Filled => ThemeTextColor::OnPrimary,
        ButtonKind::Outlined => ThemeTextColor::OnSurface,
        ButtonKind::Close => return None,
    };
    let text = frust::text(label.to_string()).themed_family(ThemeTextType::LabelLarge);
    Some(text.themed_role(role).weight(FontWeight::MEDIUM))
}

impl<State: 'static> View<State> for ToastButtonView<State> {
    type Element = ToastButtonWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ToastButtonWidget {
        ToastButtonWidget {
            kind: self.kind,
            label: button_label(self.kind, &self.label).map(|v| build_child::<State, _>(&v, ctx)),
            label_text: self.label.clone(),
            slot: self.slot,
            hits: self.hits.clone(),
            pressed: false,
            captured: false,
            hovered: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ToastButtonWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = reconcile_view_slot::<State, TextView>(
            button_label(prev.kind, &prev.label).as_ref(),
            button_label(self.kind, &self.label).as_ref(),
            &mut element.label,
            ctx,
        );
        if prev.kind != self.kind {
            element.kind = self.kind;
            flags |= ChangeFlags::PAINT;
        }
        element.label_text = self.label.clone();
        element.slot = self.slot;
        element.hits = self.hits.clone();
        flags
    }

    fn teardown(&self, element: &mut ToastButtonWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(v), Some(p)) = (button_label(self.kind, &self.label), element.label.as_mut()) {
            teardown_child::<State, _>(&v, p, ctx);
        }
    }
}

/// The retained card button.
struct ToastButtonWidget {
    kind: ButtonKind,
    label: Option<ChildPod>,
    label_text: String,
    slot: usize,
    hits: Rc<Cell<Option<usize>>>,
    pressed: bool,
    captured: bool,
    hovered: bool,
}

impl ToastButtonWidget {
    fn fire(&mut self, ctx: &mut EventCtx) {
        self.hits.set(Some(self.slot));
        ctx.request_redraw();
    }

    fn pointer(
        &mut self,
        ctx: &mut EventCtx,
        phase: PointerPhase,
        pos: Point,
        primary: bool,
    ) -> EventResult {
        let inside = Rect::from_origin_size(Point::ZERO, ctx.size()).contains(pos);
        match phase {
            PointerPhase::Down if primary && inside => {
                // A mouse press takes focus; a touch tap leaves it alone.
                if ctx.pointer_id().source == PointerSource::Mouse {
                    ctx.request_focus();
                }
                (self.pressed, self.captured) = (true, true);
                ctx.capture_pointer();
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move if self.captured => {
                if inside != self.pressed {
                    self.pressed = inside;
                    ctx.request_redraw();
                }
                EventResult::Handled
            }
            PointerPhase::Move => {
                if inside {
                    ctx.claim_hover();
                }
                if inside != self.hovered {
                    self.hovered = inside;
                    ctx.request_redraw();
                }
                EventResult::Ignored
            }
            PointerPhase::Up | PointerPhase::Cancel if self.captured => {
                (self.pressed, self.captured) = (false, false);
                if phase == PointerPhase::Up && inside {
                    self.fire(ctx);
                }
                ctx.request_redraw();
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }
}

impl Widget for ToastButtonWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let Some(label) = self.label.as_mut() else {
            return bc.constrain(Size::new(CLOSE_SIZE, CLOSE_SIZE));
        };
        let max = Size::new(
            (bc.max().width - 2.0 * BUTTON_PAD_X).max(0.0),
            BUTTON_HEIGHT,
        );
        let l = label.layout_child(ctx, &BoxConstraints::loose(max));
        let size = bc.constrain(Size::new(l.width + 2.0 * BUTTON_PAD_X, BUTTON_HEIGHT));
        let at = Point::new((size.width - l.width) / 2.0, (size.height - l.height) / 2.0);
        label.set_origin(at);
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.hovered = ctx.is_hovered();
        let pal = card_palette(Theme::from_paint_ctx(ctx));
        let ring = ctx.is_focused_for_ring();
        let (origin, size) = (ctx.origin(), ctx.size());
        let ink = match self.kind {
            ButtonKind::Filled => {
                scene.fill_rounded_rect(origin, size, BUTTON_RADIUS, pal.accent);
                pal.on_accent
            }
            ButtonKind::Outlined => {
                stroke_round_rect(scene, origin, size, OUTLINE_WIDTH, pal.outline);
                pal.ink
            }
            ButtonKind::Close => pal.ink,
        };
        let wash = if self.pressed {
            Some(PRESS_WASH_ALPHA)
        } else if self.hovered {
            Some(HOVER_WASH_ALPHA)
        } else {
            None
        };
        if let Some(alpha) = wash {
            scene.fill_rounded_rect(origin, size, BUTTON_RADIUS, with_alpha(ink, alpha));
        }
        match self.label.as_mut() {
            Some(label) => label.paint_child(ctx, scene),
            None => {
                let c = origin + Vec2::new(size.width / 2.0, size.height / 2.0);
                let color = if wash.is_some() { pal.ink } else { pal.muted };
                let (a, b) = (
                    Vec2::new(CLOSE_ARM, CLOSE_ARM),
                    Vec2::new(CLOSE_ARM, -CLOSE_ARM),
                );
                scene.stroke_line(c - a, c + a, CLOSE_STROKE, color);
                scene.stroke_line(c - b, c + b, CLOSE_STROKE, color);
            }
        }
        if ring {
            stroke_round_rect(scene, origin, size, RING_WIDTH, pal.accent);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Semantics(routed) => {
                if ctx.semantics_slot() == Some(0) && routed.action == Action::Click {
                    self.fire(ctx);
                    return EventResult::Handled;
                }
                EventResult::Ignored
            }
            InputEvent::Key(key) if ctx.has_focus() && key.is_activation() => {
                self.fire(ctx);
                EventResult::Handled
            }
            InputEvent::Pointer(p) => self.pointer(ctx, p.phase, p.position, presses(p)),
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let id = ctx.push_node(Role::Button, |node| {
            node.set_label(self.label_text.as_str());
            node.add_action(Action::Click);
        });
        if ctx.has_focus() {
            ctx.set_focused(id);
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    frust::authoring::visit_children!(label);
}

/// A [`ToastSpec`]'s identity: its id, or else its title and message.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ToastKey {
    named: bool,
    text: String,
}

fn keys_of<State: 'static>(specs: &[ToastSpec<State>]) -> Vec<ToastKey> {
    let key = |spec: &ToastSpec<State>| match &spec.id {
        Some(id) => ToastKey {
            named: true,
            text: id.clone(),
        },
        None => {
            let title = spec.title.as_deref().unwrap_or_default();
            ToastKey {
                named: false,
                text: format!("{title}\u{1f}{}", spec.message),
            }
        }
    };
    specs.iter().map(key).collect()
}

/// Where each previous list position went in the next list (`None`:
/// removed). `spent[i]` marks a previous entry that is dismissed or exiting.
///
/// Within one identity the entries keep their order. When the next list
/// holds fewer of an identity, the spent entries go first (oldest first),
/// then the oldest live ones; so a spent entry never takes over a live
/// duplicate's spec, and a live duplicate keeps its own entry.
fn match_positions(prev: &[ToastKey], spent: &[bool], next: &[ToastKey]) -> Vec<Option<usize>> {
    let mut out = vec![None; prev.len()];
    let mut seen = vec![false; prev.len()];
    for first in 0..prev.len() {
        if seen[first] {
            continue;
        }
        let key = &prev[first];
        let group: Vec<usize> = (first..prev.len()).filter(|&i| prev[i] == *key).collect();
        let targets: Vec<usize> = (0..next.len()).filter(|&n| next[n] == *key).collect();
        let mut drop = group.len().saturating_sub(targets.len());
        let mut keep = vec![true; group.len()];
        for pass_spent in [true, false] {
            for (k, &i) in group.iter().enumerate() {
                if drop > 0 && keep[k] && spent[i] == pass_spent {
                    keep[k] = false;
                    drop -= 1;
                }
            }
        }
        let kept = group.iter().zip(&keep).filter(|(_, k)| **k);
        for ((&i, _), n) in kept.zip(targets) {
            out[i] = Some(n);
        }
        for &i in &group {
            seen[i] = true;
        }
    }
    out
}

/// A declarative typed toast list. See [`toast_host_with`].
pub struct GlyphToastHostView<State: 'static> {
    toasts: Vec<ToastSpec<State>>,
    anchor: ToastAnchor,
    max_visible: usize,
    width: Option<f64>,
}

/// Create the typed, controlled toast host over `toasts` (oldest first). See
/// the [module docs](self). The app owns the list and removes an entry when
/// its `on_dismiss` fires:
///
/// ```
/// use frust_glyph::{GlyphToastHostView, ToastDismiss, toast_host_with, toast_spec};
///
/// struct App { jobs: Vec<String> }
///
/// fn toasts(app: &App) -> GlyphToastHostView<App> {
///     toast_host_with(app.jobs.iter().map(|job| {
///         let id = job.clone();
///         toast_spec(format!("{job} needs input"))
///             .id(job.clone())
///             .sticky()
///             .action("Open", |_: &mut App| {})
///             .primary_action("Approve", |_: &mut App| {})
///             .on_dismiss(move |app: &mut App, _: ToastDismiss| app.jobs.retain(|j| *j != id))
///     }).collect())
/// }
/// # let _ = toasts(&App { jobs: vec!["build".into()] });
/// ```
pub fn toast_host_with<State: 'static>(toasts: Vec<ToastSpec<State>>) -> GlyphToastHostView<State> {
    GlyphToastHostView {
        toasts,
        anchor: ToastAnchor::default(),
        max_visible: 1,
        width: None,
    }
}

impl<State: 'static> GlyphToastHostView<State> {
    /// Where the cards sit (default [`ToastAnchor::BottomCenter`]).
    pub fn anchor(mut self, anchor: ToastAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// How many toasts show at once (default 1, at least 1), stacked with
    /// the newest nearest the anchored edge.
    pub fn max_visible(mut self, max_visible: usize) -> Self {
        self.max_visible = max_visible.max(1);
        self
    }

    /// A fixed card width, clamped to the width available; without one a
    /// card sizes to its content.
    pub fn width(mut self, width: f64) -> Self {
        self.width = Some(width);
        self
    }
}

/// One host entry: a card pod with its timeline. The entries that are not
/// `frozen` stand, in order, for the current list's specs one to one.
struct HostEntry {
    pod: ChildPod,
    timeline: Timeline,
    /// The hold limit; `None` for a sticky toast.
    hold: Option<Duration>,
    /// Dismissed (exit started); the app has yet to remove it.
    dismissed: bool,
    /// Removed from the list: already torn down, painted until its exit
    /// ends, then dropped.
    frozen: bool,
}

impl HostEntry {
    /// Shown and taking input: entering or holding.
    fn live(&self) -> bool {
        !self.frozen && matches!(self.timeline.phase, ToastPhase::Enter | ToastPhase::Hold)
    }

    /// Dismissed or past its hold: the first removed when its key thins out
    /// (see [`match_positions`]).
    fn spent(&self) -> bool {
        self.dismissed || !self.live()
    }

    fn new<State: 'static>(spec: &ToastSpec<State>, ctx: &mut BuildCtx<'_>) -> Self {
        HostEntry {
            pod: build_child(spec, ctx),
            timeline: Timeline::new(),
            hold: spec.hold(),
            dismissed: false,
            frozen: false,
        }
    }
}

fn card(pod: &ChildPod) -> Option<&ToastCardWidget> {
    (pod.widget() as &dyn Any).downcast_ref()
}

fn card_mut(pod: &mut ChildPod) -> Option<&mut ToastCardWidget> {
    (pod.widget_mut_for_rebuild() as &mut dyn Any).downcast_mut()
}

/// The retained widget for a [`GlyphToastHostView`].
pub struct GlyphToastHostWidget {
    entries: Vec<HostEntry>,
    anchor: ToastAnchor,
    max_visible: usize,
    width: Option<f64>,
}

impl GlyphToastHostWidget {
    /// Dismiss the oldest live, undismissed entries past `max_visible` with
    /// [`ToastDismiss::Replaced`]; whether any was.
    fn enforce_window(&mut self) -> bool {
        let live: Vec<usize> = (0..self.entries.len())
            .filter(|&i| self.entries[i].live() && !self.entries[i].dismissed)
            .collect();
        let excess = live.len().saturating_sub(self.max_visible);
        for &i in &live[..excess] {
            let entry = &mut self.entries[i];
            entry.dismissed = true;
            entry.timeline.begin_exit();
            if let Some(card) = card_mut(&mut entry.pod) {
                card.owe(ToastDismiss::Replaced);
            }
        }
        if excess > 0 {
            mark_pending_result_flush();
        }
        excess > 0
    }

    /// Start the exit of every entry whose own input dismissed it.
    fn collect_dismissals(&mut self, ctx: &mut EventCtx) {
        let mut any = false;
        for entry in self.entries.iter_mut().filter(|e| !e.frozen) {
            let taken = card_mut(&mut entry.pod).and_then(|c| c.dismissed.take());
            if taken.is_some() && !entry.dismissed {
                entry.dismissed = true;
                entry.timeline.begin_exit();
                any = true;
            }
        }
        if any {
            // The exiting card leaves its stack slot.
            ctx.request_layout();
            ctx.request_redraw();
        }
    }

    /// The card constraints for `avail` width.
    fn card_constraints(&self, avail: f64) -> BoxConstraints {
        match self.width {
            Some(w) => {
                let w = w.min(avail).max(0.0);
                BoxConstraints::new(Size::new(w, 0.0), Size::new(w, f64::INFINITY))
            }
            None => BoxConstraints::new(Size::ZERO, Size::new(avail, f64::INFINITY)),
        }
    }
}

impl<State: 'static> View<State> for GlyphToastHostView<State> {
    type Element = GlyphToastHostWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphToastHostWidget {
        let entries = self
            .toasts
            .iter()
            .map(|spec| HostEntry::new(spec, ctx))
            .collect();
        let mut host = GlyphToastHostWidget {
            entries,
            anchor: self.anchor,
            max_visible: self.max_visible,
            width: self.width,
        };
        host.enforce_window();
        host
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphToastHostWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let structural = ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        let mut flags = ChangeFlags::NONE;
        if (prev.anchor, prev.max_visible, prev.width)
            != (self.anchor, self.max_visible, self.width)
        {
            flags |= structural;
        }
        element.anchor = self.anchor;
        element.max_visible = self.max_visible;
        element.width = self.width;

        // The entries not frozen are the previous list, in order.
        let mut listed: Vec<(usize, HostEntry)> = Vec::new();
        let mut frozen: Vec<(usize, HostEntry)> = Vec::new();
        for (at, entry) in std::mem::take(&mut element.entries).into_iter().enumerate() {
            if !entry.frozen {
                listed.push((at, entry));
            } else if entry.timeline.phase == ToastPhase::Done {
                flags |= structural;
            } else {
                frozen.push((at, entry));
            }
        }
        debug_assert_eq!(listed.len(), prev.toasts.len());
        let spent: Vec<bool> = listed.iter().map(|(_, e)| e.spent()).collect();
        let to = match_positions(&keys_of(&prev.toasts), &spent, &keys_of(&self.toasts));
        let mut kept: Vec<Option<HostEntry>> = self.toasts.iter().map(|_| None).collect();
        for ((p, (at, mut entry)), n) in listed.into_iter().enumerate().zip(to) {
            let Some(prev_spec) = prev.toasts.get(p) else {
                flags |= structural;
                continue;
            };
            if let Some(n) = n {
                flags |= rebuild_child(prev_spec, &self.toasts[n], &mut entry.pod, ctx);
                entry.hold = self.toasts[n].hold();
                kept[n] = Some(entry);
                continue;
            }
            // Removed: tear it down now, while its view is in hand, and keep
            // the pod only to paint its exit.
            teardown_child(prev_spec, &mut entry.pod, ctx);
            entry.pod.set_focused(false);
            entry.frozen = true;
            entry.timeline.begin_exit();
            flags |= structural;
            if entry.timeline.phase != ToastPhase::Done {
                frozen.push((at, entry));
            }
        }
        frozen.sort_by_key(|(at, _)| *at);
        let mut entries: Vec<HostEntry> = Vec::with_capacity(kept.len() + frozen.len());
        for (n, slot) in kept.into_iter().enumerate() {
            entries.push(slot.unwrap_or_else(|| {
                flags |= structural;
                HostEntry::new(&self.toasts[n], ctx)
            }));
        }
        for (at, entry) in frozen {
            entries.insert(at.min(entries.len()), entry);
        }
        element.entries = entries;
        if element.enforce_window() {
            flags |= structural;
        }
        flags
    }

    fn teardown(&self, element: &mut GlyphToastHostWidget, ctx: &mut BuildCtx<'_>) {
        let listed = element.entries.iter_mut().filter(|e| !e.frozen);
        for (spec, entry) in self.toasts.iter().zip(listed) {
            teardown_child(spec, &mut entry.pod, ctx);
        }
        element.entries.clear();
    }
}

impl Widget for GlyphToastHostWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let insets = ctx.window_insets().padding();
        let max = bc.max();
        let avail = if max.width.is_finite() {
            (max.width - 2.0 * EDGE_MARGIN - insets.left - insets.right).max(0.0)
        } else {
            f64::INFINITY
        };
        let card_bc = self.card_constraints(avail);
        let mut natural = Size::ZERO;
        for entry in &mut self.entries {
            if entry.timeline.phase == ToastPhase::Done {
                continue;
            }
            let s = entry.pod.layout_child(ctx, &card_bc);
            if entry.live() {
                natural.width = natural.width.max(s.width);
                natural.height += s.height + STACK_GAP;
            }
        }
        natural.height = (natural.height - STACK_GAP).max(0.0);
        let size = bc.constrain(Size::new(
            if max.width.is_finite() {
                max.width
            } else {
                natural.width
            },
            if max.height.is_finite() {
                max.height
            } else {
                natural.height
            },
        ));
        // Newest nearest the anchored edge; an exiting card keeps its spot.
        let mut offset = 0.0;
        for entry in self.entries.iter_mut().rev().filter(|e| e.live()) {
            let s = entry.pod.size();
            let mut origin = anchor_origin(self.anchor, size, s, insets);
            origin.y += if self.anchor.is_top() {
                offset
            } else {
                -offset
            };
            entry.pod.set_origin(origin);
            offset += s.height + STACK_GAP;
        }
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let reduce_motion = theme.map(|t| t.motion.reduce_motion).unwrap_or(false);
        let (enter, exit) = resolve_timings(reduce_motion);
        let now = ctx.frame_time();
        let sign = if self.anchor.is_top() { -1.0 } else { 1.0 };
        let (mut transition, mut paced, mut relayout, mut owed) = (false, false, false, false);
        for entry in &mut self.entries {
            let before = entry.timeline.phase;
            if before == ToastPhase::Done {
                continue;
            }
            let hovered = card(&entry.pod).is_some_and(|c| c.hovered);
            let paused = hovered || entry.pod.holds_live_focus();
            let hold = if entry.dismissed || entry.frozen {
                None
            } else {
                entry.hold
            };
            let shown = entry.timeline.step(now, enter, exit, hold, paused);
            let after = entry.timeline.phase;
            if before == ToastPhase::Hold && after == ToastPhase::Exit && hold.is_some() {
                entry.dismissed = true;
                if let Some(card) = card_mut(&mut entry.pod) {
                    card.owe(ToastDismiss::Timeout);
                }
                (owed, relayout) = (true, true);
            }
            match after {
                ToastPhase::Done => {
                    // One more frame, so a rebuild drops or keeps it spent.
                    (relayout, transition) = (true, true);
                    continue;
                }
                ToastPhase::Enter | ToastPhase::Exit => transition = true,
                // Bookkeeping toward the limit only; a sticky hold is at rest.
                ToastPhase::Hold => paced |= hold.is_some(),
            }
            paint_sliding(&mut entry.pod, ctx, scene, shown, sign);
        }
        if owed {
            mark_pending_result_flush();
        }
        if relayout {
            ctx.request_layout();
        }
        if transition {
            ctx.request_frame();
        } else if paced {
            ctx.request_frame_paced();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            for entry in self.entries.iter_mut().filter(|e| !e.frozen) {
                route_event_single(&mut entry.pod, ctx, event);
            }
            self.collect_dismissals(ctx);
            return EventResult::Ignored;
        }
        retire_stale_focus_links(
            self.entries
                .iter_mut()
                .filter(|e| e.live())
                .map(|e| &mut e.pod),
        );
        let result = if event.is_focus_routed() {
            let focused = self
                .entries
                .iter_mut()
                .find(|e| e.live() && e.pod.holds_live_focus());
            match focused {
                Some(entry) => entry.pod.event_child(ctx, event),
                None => EventResult::Ignored,
            }
        } else if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| !e.frozen && e.pod.is_active())
        {
            route_event_single(&mut entry.pod, ctx, event)
        } else {
            // Hit-test the live cards, topmost (last painted) first; outside
            // them the host stays transparent.
            let pos = event.position();
            let mut result = EventResult::Ignored;
            let mut claimant = None;
            for (i, entry) in self.entries.iter_mut().enumerate().rev() {
                if !entry.live() || !entry.pod.contains(pos) {
                    continue;
                }
                let (r, claimed) = event_child_reporting_claim(&mut entry.pod, ctx, event);
                if claimed {
                    claimant = Some(i);
                }
                if r == EventResult::Handled {
                    result = r;
                    break;
                }
            }
            if let Some(k) = claimant {
                for (i, entry) in self.entries.iter_mut().enumerate() {
                    if i != k && entry.pod.is_focused() {
                        entry.pod.set_focused(false);
                    }
                }
            }
            result
        };
        self.collect_dismissals(ctx);
        result
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.visit_focus_children(&mut |pod| pod.semantics_child(ctx));
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.entries.iter().for_each(|e| visitor(&e.pod));
    }

    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        let live = self.entries.iter().filter(|e| e.live() && !e.dismissed);
        live.for_each(|e| visitor(&e.pod));
    }

    /// Positions its cards and paints nothing of its own.
    fn hit_test_self(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::authoring::BuildCtx;

    fn ft_ms(ms: f64) -> FrameTime {
        FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    fn build_host(pending: Vec<String>) -> ToastHostWidget {
        let view: ToastHostView = toast_host(pending);
        let mut counter = 0u64;
        <ToastHostView as View<()>>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    // -- Toast leaf -----------------------------------------------------

    #[derive(Default)]
    struct RecordingScene {
        rrects: Vec<(Point, Size, f64, Color)>,
        shadows: Vec<(Point, Size, f64, f64, Color)>,
        transforms: Vec<Affine>,
        transform_pops: u32,
        layers: Vec<(Point, Size, f32)>,
        layer_pops: u32,
    }

    impl PaintScene for RecordingScene {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn draw_shadow(&mut self, o: Point, s: Size, radius: f64, std_dev: f64, color: Color) {
            self.shadows.push((o, s, radius, std_dev, color));
        }
        fn push_transform(&mut self, transform: Affine) {
            self.transforms.push(transform);
        }
        fn pop_transform(&mut self) {
            self.transform_pops += 1;
        }
        fn push_layer(&mut self, origin: Point, size: Size, alpha: f32) {
            self.layers.push((origin, size, alpha));
        }
        fn pop_layer(&mut self) {
            self.layer_pops += 1;
        }
    }

    fn build_toast(message: &str) -> ToastWidget {
        let view: ToastView = toast(message);
        let mut counter = 0u64;
        <ToastView as View<()>>::build(&view, &mut BuildCtx::new(&mut counter))
    }

    #[test]
    fn toast_paints_shadow_surface_dot_and_message() {
        use frust::authoring::LayoutCtx;
        use frust::authoring::text::TextContext;
        use std::any::Any;

        let mut w = build_toast("Saved");
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        let size = w.layout(&mut lctx, &BoxConstraints::loose(Size::new(400.0, 200.0)));
        let mut ctx = PaintCtx::new(Point::ZERO, size);
        let mut scene = RecordingScene::default();
        w.paint(&mut ctx, &mut scene);
        assert_eq!(scene.shadows.len(), 1);
        assert_eq!(scene.rrects.len(), 2, "surface rect + dot rect");
        assert_eq!(scene.rrects[0].3, FALLBACK_SURFACE);
    }

    #[test]
    fn variant_selects_the_dot_color_unthemed() {
        for (variant, expected) in [
            (ToastVariant::Plain, FALLBACK_PLAIN),
            (ToastVariant::Info, FALLBACK_INFO),
            (ToastVariant::Success, FALLBACK_SUCCESS),
            (ToastVariant::Warning, FALLBACK_WARNING),
            (ToastVariant::Error, FALLBACK_ERROR),
        ] {
            assert_eq!(ToastWidget::resolve_dot_color(None, variant), expected);
        }
    }

    #[test]
    fn glyph_tokens_resolve_dark_and_light() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(frust::Brightness::Light);
        assert_eq!(
            ToastWidget::resolve_surface_color(Some(&dark)),
            dark.scheme().surface_container_highest
        );
        assert_eq!(
            ToastWidget::resolve_surface_color(Some(&light)),
            light.scheme().surface_container_highest
        );
        assert_ne!(
            dark.scheme().surface_container_highest,
            light.scheme().surface_container_highest
        );
        // Status-based variants resolve StatusPalette per brightness.
        let dark_success = ToastWidget::resolve_dot_color(Some(&dark), ToastVariant::Success);
        let light_success = ToastWidget::resolve_dot_color(Some(&light), ToastVariant::Success);
        assert_eq!(
            dark_success,
            dark.extension::<StatusPalette>().unwrap().dark.success
        );
        assert_eq!(
            light_success,
            light.extension::<StatusPalette>().unwrap().light.success
        );
    }

    // -- ToastHost: queue policy (v1: single visible, FIFO) --------------

    #[test]
    fn only_one_toast_is_active_at_a_time_and_starts_the_first_request() {
        let host = build_host(vec!["first".to_string(), "second".to_string()]);
        let active = host
            .active
            .as_ref()
            .expect("first request starts immediately");
        assert_eq!(active.message, "first");
        assert_eq!(active.timeline.phase, ToastPhase::Enter);
        assert_eq!(host.next_index, 0, "not yet advanced past the active item");
    }

    #[test]
    fn finishing_a_toast_starts_the_next_queued_one_on_rebuild() {
        let mut host = build_host(vec!["first".to_string(), "second".to_string()]);
        let (enter, exit) = resolve_timings(false);

        // Drive fully through enter -> hold -> exit -> Done.
        let mut t = 0.0;
        loop {
            host.advance(ft_ms(t), enter, exit);
            if matches!(
                host.active.as_ref().map(|a| a.timeline.phase),
                Some(ToastPhase::Done)
            ) {
                break;
            }
            t += 50.0;
            assert!(t < 10_000.0, "timeline never reached Done");
        }

        let view: ToastHostView = toast_host(vec!["first".to_string(), "second".to_string()]);
        let mut counter = 0u64;
        <ToastHostView as View<()>>::rebuild(
            &view,
            &view,
            &mut host,
            &mut BuildCtx::new(&mut counter),
        );

        assert_eq!(host.next_index, 1, "advanced past the finished first toast");
        let active = host.active.as_ref().expect("the second request starts");
        assert_eq!(active.message, "second");
        assert_eq!(active.timeline.phase, ToastPhase::Enter);
    }

    // -- ToastHost: rebuild flags (a structural
    // queue change (start or teardown of the active pod) MUST report LAYOUT,
    // or a layout-skip shell (Android) leaves a fresh/torn-down child pod
    // unlaid-out — see the module's diagnosis doc comment) -----------------

    #[test]
    fn rebuild_reports_layout_when_a_pushed_toast_starts() {
        let mut host = build_host(vec![]);
        assert!(host.active.is_none(), "nothing queued yet");

        let prev_view: ToastHostView = toast_host(vec![]);
        let next_view: ToastHostView = toast_host(vec!["hello".to_string()]);
        let mut counter = 0u64;
        let flags = <ToastHostView as View<()>>::rebuild(
            &next_view,
            &prev_view,
            &mut host,
            &mut BuildCtx::new(&mut counter),
        );

        assert!(host.active.is_some(), "the pushed toast starts immediately");
        assert!(
            flags.needs_layout(),
            "a newly-started toast's child pod has never been laid out — \
             the rebuild that builds it MUST report LAYOUT, or a \
             layout-skip shell (Android) leaves it at Size::ZERO for its \
             whole lifecycle"
        );
    }

    #[test]
    fn honoring_rebuild_flags_after_a_push_always_lays_out_the_new_child() {
        // Mirrors the Android-shaped sequence: a shell that trusts the
        // returned ChangeFlags and only calls `layout` when they say to. If
        // `rebuild` under-reports (PAINT-only), a shell honoring that
        // literally paints a never-laid-out (Size::ZERO) child — this test
        // drives exactly that shell contract and confirms the toast layer
        // paints nonzero.
        let mut host = build_host(vec![]);
        let prev_view: ToastHostView = toast_host(vec![]);
        let next_view: ToastHostView = toast_host(vec!["hello".to_string()]);
        let mut counter = 0u64;
        let flags = <ToastHostView as View<()>>::rebuild(
            &next_view,
            &prev_view,
            &mut host,
            &mut BuildCtx::new(&mut counter),
        );

        // The shell contract under test: only relayout when flags say so.
        if flags.needs_layout() {
            layout_host(&mut host, &BoxConstraints::tight(Size::new(400.0, 800.0)));
        }

        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(400.0, 800.0));
        let mut scene = RecordingScene::default();
        host.paint(&mut ctx, &mut scene);

        assert_eq!(scene.layers.len(), 1, "the active toast paints a layer");
        let (_, layer_size, _) = scene.layers[0];
        assert!(
            layer_size.width > 0.0 && layer_size.height > 0.0,
            "the toast layer must be nonzero — a zero size means the shell \
             skipped layout on a flags contract it correctly honored, i.e. \
             the bug this task fixes: {layer_size:?}"
        );
    }

    #[test]
    fn rebuild_reports_layout_when_a_finished_toast_tears_down() {
        let mut host = build_host(vec!["first".to_string(), "second".to_string()]);
        let (enter, exit) = resolve_timings(false);

        // Drive fully through enter -> hold -> exit -> Done.
        let mut t = 0.0;
        loop {
            host.advance(ft_ms(t), enter, exit);
            if matches!(
                host.active.as_ref().map(|a| a.timeline.phase),
                Some(ToastPhase::Done)
            ) {
                break;
            }
            t += 50.0;
            assert!(t < 10_000.0, "timeline never reached Done");
        }

        let view: ToastHostView = toast_host(vec!["first".to_string(), "second".to_string()]);
        let mut counter = 0u64;
        let flags = <ToastHostView as View<()>>::rebuild(
            &view,
            &view,
            &mut host,
            &mut BuildCtx::new(&mut counter),
        );

        assert!(
            flags.needs_layout(),
            "tearing down the finished toast and starting the next is also \
             a structural change and must report LAYOUT"
        );
    }

    #[test]
    fn idle_host_with_no_pending_requests_requests_no_frame() {
        let mut host = build_host(vec![]);
        assert!(host.active.is_none());
        let mut ctx = PaintCtx::new(Point::ZERO, Size::ZERO);
        let mut scene = RecordingScene::default();
        host.paint(&mut ctx, &mut scene);
        assert!(!ctx.needs_frame());
    }

    // -- ToastHost: timeline (enter -> hold 2.4s -> exit), fake frame times --

    #[test]
    fn timeline_progresses_enter_then_hold_then_exit_then_done() {
        let mut host = build_host(vec!["hello".to_string()]);
        let (enter, exit) = resolve_timings(false);

        // Seed the clock; still Enter, shown starts at 0.
        let shown0 = host.advance(ft_ms(0.0), enter, exit).unwrap();
        assert!(shown0.abs() < 1e-6);
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Enter
        );

        // Past the 220ms enter duration: settles into Hold at shown == 1.0.
        let shown_settled = host.advance(ft_ms(300.0), enter, exit).unwrap();
        assert!((shown_settled - 1.0).abs() < 1e-6);
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Hold
        );

        // Advance through most of the 2.4s hold: still Hold.
        host.advance(ft_ms(300.0 + 2000.0), enter, exit);
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Hold
        );

        // Past the full 2.4s hold: flips to Exit (this call only flips the
        // phase; the exit driver itself is created and seeded on the *next*
        // call, mirroring the enter driver's own seed-then-settle shape
        // above).
        host.advance(ft_ms(300.0 + 2500.0), enter, exit);
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Exit
        );

        // Seed the exit driver's clock.
        let shown_exit_seed = host
            .advance(ft_ms(300.0 + 2500.0 + 10.0), enter, exit)
            .unwrap();
        assert!(
            (shown_exit_seed - 1.0).abs() < 1e-6,
            "exit starts fully shown"
        );
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Exit
        );

        // Past the 150ms exit duration: settles into Done, shown == 0.
        let shown_done = host
            .advance(ft_ms(300.0 + 2500.0 + 10.0 + 300.0), enter, exit)
            .unwrap();
        assert!(shown_done.abs() < 1e-6);
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Done
        );
    }

    #[test]
    fn reduce_motion_uses_the_fast_linear_crossfade_timing() {
        let (enter, exit) = resolve_timings(true);
        assert_eq!(
            enter,
            Timing::Duration(REDUCE_MOTION_DURATION, Curve::Linear)
        );
        assert_eq!(
            exit,
            Timing::Duration(REDUCE_MOTION_DURATION, Curve::Linear)
        );
    }

    #[test]
    fn paint_at_enter_start_emits_translated_faded_layer() {
        let mut host = build_host(vec!["hi".to_string()]);
        {
            use frust::authoring::LayoutCtx;
            use frust::authoring::text::TextContext;
            use std::any::Any;
            let mut tcx = TextContext::new();
            let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
            host.layout(&mut lctx, &BoxConstraints::loose(Size::new(300.0, 100.0)));
        }
        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(200.0, 50.0));
        let mut scene = RecordingScene::default();
        host.paint(&mut ctx, &mut scene);
        assert_eq!(scene.transforms.len(), 1);
        assert_eq!(scene.transform_pops, 1);
        assert_eq!(scene.layers.len(), 1);
        assert_eq!(scene.layer_pops, 1);
        // At the very start of Enter (FrameTime::ZERO seeds the clock), shown
        // is 0: fully faded and offset fully above the resting position.
        assert_eq!(scene.layers[0].2, 0.0);
        assert!(ctx.needs_frame());
    }

    #[test]
    fn hold_phase_paces_frame_requests_but_enter_and_exit_do_not() {
        let mut host = build_host(vec!["hi".to_string()]);
        {
            use frust::authoring::LayoutCtx;
            use frust::authoring::text::TextContext;
            use std::any::Any;
            let mut tcx = TextContext::new();
            let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
            host.layout(&mut lctx, &BoxConstraints::loose(Size::new(300.0, 100.0)));
        }

        // Enter (the freshly-built default phase): a genuine transition,
        // unpaced.
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Enter
        );
        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(300.0, 100.0));
        let mut scene = RecordingScene::default();
        host.paint(&mut ctx, &mut scene);
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Enter
        );
        assert!(
            !ctx.needs_frame_paced_only(),
            "Enter is a genuine transition and must run unpaced"
        );

        // Force into Hold — mirrors the file's other tests' direct phase
        // manipulation via `advance`/field access (same-file `tests`
        // submodule has private-field access); elapsed-time bookkeeping only,
        // so it must pace.
        host.active.as_mut().unwrap().timeline.phase = ToastPhase::Hold;
        host.active.as_mut().unwrap().timeline.last_time = None;
        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(300.0, 100.0));
        let mut scene = RecordingScene::default();
        host.paint(&mut ctx, &mut scene);
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Hold
        );
        assert!(
            ctx.needs_frame_paced_only(),
            "Hold's only need is elapsed-time bookkeeping toward \
             HOLD_DURATION — it must pace to the mobile frame gate's \
             cosmetic-loop rate"
        );

        // Force into Exit: a genuine transition again, unpaced.
        host.active.as_mut().unwrap().timeline.phase = ToastPhase::Exit;
        host.active.as_mut().unwrap().timeline.driver = None;
        let mut ctx = PaintCtx::new(Point::ZERO, Size::new(300.0, 100.0));
        let mut scene = RecordingScene::default();
        host.paint(&mut ctx, &mut scene);
        assert_eq!(
            host.active.as_ref().unwrap().timeline.phase,
            ToastPhase::Exit
        );
        assert!(
            !ctx.needs_frame_paced_only(),
            "Exit is a genuine transition and must run unpaced"
        );
    }

    // -- ToastHost: anchoring (framework-side positioning) -------------------

    /// Lay `host` out under `bc` with a fresh (empty) `TextContext` — every
    /// active toast contains a `Text` child needing one threaded (mirrors
    /// `paint_at_enter_start_emits_translated_faded_layer`'s inline setup).
    fn layout_host(host: &mut ToastHostWidget, bc: &BoxConstraints) -> Size {
        use frust::authoring::LayoutCtx;
        use frust::authoring::text::TextContext;
        use std::any::Any;
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        host.layout(&mut lctx, bc)
    }

    #[test]
    fn default_anchor_is_bottom_center() {
        assert_eq!(ToastAnchor::default(), ToastAnchor::BottomCenter);
    }

    #[test]
    fn default_anchor_positions_bottom_center_with_margin_no_insets() {
        let mut host = build_host(vec!["hi".to_string()]);
        let size = layout_host(&mut host, &BoxConstraints::tight(Size::new(400.0, 800.0)));
        assert_eq!(size, Size::new(400.0, 800.0), "host fills the full bc");

        let active = host.active.as_ref().expect("toast starts immediately");
        let toast_size = active.child.size();
        let origin = active.child.origin();

        let center_x = origin.x + toast_size.width / 2.0;
        assert!(
            (center_x - 200.0).abs() < 1e-6,
            "toast rect centers horizontally: {center_x}"
        );
        let bottom_edge = origin.y + toast_size.height;
        assert!(
            (bottom_edge - (800.0 - EDGE_MARGIN)).abs() < 1e-6,
            "toast rect's bottom edge sits EDGE_MARGIN above the host bottom: {bottom_edge}"
        );
    }

    #[test]
    fn default_anchor_bottom_margin_additionally_respects_the_bottom_inset() {
        use frust::authoring::text::TextContext;
        use frust::authoring::{WindowEdgeInsets, WindowInsets};
        use frust_core::RenderRoot;

        fn logic(_: &mut ()) -> ToastHostView {
            toast_host(vec!["hi".to_string()])
        }
        let mut root: RenderRoot<(), ToastHostView> = RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        root.set_insets(WindowInsets::new(
            WindowEdgeInsets::new(0.0, 0.0, 0.0, 34.0),
            WindowEdgeInsets::ZERO,
        ));
        let mut tcx = TextContext::new();
        let size = root.layout_with_text(Size::new(400.0, 800.0), &mut tcx);
        assert_eq!(size, Size::new(400.0, 800.0));

        let id = root.root_id().expect("root built");
        let widget = (root.tree().pod(id).expect("root pod").widget() as &dyn std::any::Any)
            .downcast_ref::<ToastHostWidget>()
            .expect("root is a ToastHostWidget");
        let active = widget.active.as_ref().expect("toast starts immediately");
        let toast_size = active.child.size();
        let origin = active.child.origin();
        let bottom_edge = origin.y + toast_size.height;
        assert!(
            (bottom_edge - (800.0 - EDGE_MARGIN - 34.0)).abs() < 1e-6,
            "the 34px bottom inset widens the margin additively: {bottom_edge}"
        );
    }

    #[test]
    fn all_six_anchors_position_correctly() {
        for anchor in [
            ToastAnchor::TopLeft,
            ToastAnchor::TopCenter,
            ToastAnchor::TopRight,
            ToastAnchor::BottomLeft,
            ToastAnchor::BottomCenter,
            ToastAnchor::BottomRight,
        ] {
            let view: ToastHostView = toast_host(vec!["hi".to_string()]).anchor(anchor);
            let mut counter = 0u64;
            let mut host =
                <ToastHostView as View<()>>::build(&view, &mut BuildCtx::new(&mut counter));
            let size = layout_host(&mut host, &BoxConstraints::tight(Size::new(400.0, 800.0)));
            assert_eq!(size, Size::new(400.0, 800.0));

            let active = host.active.as_ref().expect("toast starts immediately");
            let toast_size = active.child.size();
            let origin = active.child.origin();

            let expected_x = match anchor {
                ToastAnchor::TopLeft | ToastAnchor::BottomLeft => EDGE_MARGIN,
                ToastAnchor::TopCenter | ToastAnchor::BottomCenter => {
                    (400.0 - toast_size.width) / 2.0
                }
                ToastAnchor::TopRight | ToastAnchor::BottomRight => {
                    400.0 - EDGE_MARGIN - toast_size.width
                }
            };
            let expected_y = if anchor.is_top() {
                EDGE_MARGIN
            } else {
                800.0 - EDGE_MARGIN - toast_size.height
            };
            assert!(
                (origin.x - expected_x).abs() < 1e-6,
                "{anchor:?}: x = {}, expected {expected_x}",
                origin.x
            );
            assert!(
                (origin.y - expected_y).abs() < 1e-6,
                "{anchor:?}: y = {}, expected {expected_y}",
                origin.y
            );
        }
    }

    #[test]
    fn host_never_swallows_events_inside_or_outside_the_toast_rect() {
        use frust::authoring::{
            EventCtx, EventResult, InputEvent, PointerButton, PointerEvent, PointerPhase,
        };
        use std::any::Any;

        // `ToastHostWidget` never overrides `Widget::event`, so it always
        // falls through to the default no-op — verified explicitly here so a
        // future accidental override (e.g. adding tap-to-dismiss) trips this
        // test rather than silently starting to swallow taps.
        let mut host = build_host(vec!["hi".to_string()]);
        let mut state = ();
        let state_any: &mut dyn Any = &mut state;
        let mut ectx = EventCtx::new(state_any, Point::ZERO, Size::new(400.0, 800.0));

        let ev = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Down,
            position: Point::new(5.0, 5.0),
            button: PointerButton::Primary,
        });
        assert_eq!(host.event(&mut ectx, &ev), EventResult::Ignored);
    }

    // -- ToastHost: VisitPods regression (RenderRoot::inspect) ---------------

    #[test]
    fn inspect_surfaces_the_active_toast_only_while_one_is_playing() {
        // Regression coverage for the hand-written `ActiveToast` `VisitPods`
        // impl (ported from crates/frust-widgets/tests/visit_children.rs,
        // which covered this shape before the design-system extraction). If
        // `ActiveToast::visit_pods` ever stopped forwarding to its `child`
        // field, a playing host's node list below would collapse to just
        // `["ToastHostWidget"]` — indistinguishable from the idle host, and
        // silently invisible to `WidgetTree::inspect`/devtools even though
        // the toast is actually on screen.
        use frust::authoring::text::TextContext;
        use frust_core::{InspectNode, RenderRoot};
        use std::any::Any;

        fn short_names(nodes: &[InspectNode]) -> Vec<&str> {
            nodes
                .iter()
                .map(|n| {
                    let bare = n.type_name.split('<').next().unwrap_or(n.type_name);
                    bare.rsplit("::").next().unwrap_or(bare)
                })
                .collect()
        }

        fn idle_logic(_: &mut ()) -> ToastHostView {
            toast_host(Vec::<String>::new())
        }
        let mut idle_root: RenderRoot<(), ToastHostView> = RenderRoot::new();
        let mut state = ();
        idle_root.rebuild(&mut idle_logic, &mut state);
        let mut idle_tcx = TextContext::new();
        idle_root.layout_with_text(Size::new(400.0, 400.0), &mut idle_tcx as &mut dyn Any);
        assert_eq!(short_names(&idle_root.inspect()), vec!["ToastHostWidget"]);

        fn playing_logic(_: &mut ()) -> ToastHostView {
            toast_host(vec!["hello".to_string()])
        }
        let mut playing_root: RenderRoot<(), ToastHostView> = RenderRoot::new();
        playing_root.rebuild(&mut playing_logic, &mut state);
        let mut playing_tcx = TextContext::new();
        playing_root.layout_with_text(Size::new(400.0, 400.0), &mut playing_tcx as &mut dyn Any);
        assert_eq!(
            short_names(&playing_root.inspect()),
            vec!["ToastHostWidget", "ToastWidget", "TextWidget"],
            "the active toast (and its own child) hang under the host"
        );
    }

    #[test]
    fn enter_offset_sign_flips_between_top_and_bottom_anchors() {
        fn early_enter_dy(anchor: ToastAnchor) -> f64 {
            let view: ToastHostView = toast_host(vec!["hi".to_string()]).anchor(anchor);
            let mut counter = 0u64;
            let mut host =
                <ToastHostView as View<()>>::build(&view, &mut BuildCtx::new(&mut counter));
            layout_host(&mut host, &BoxConstraints::tight(Size::new(400.0, 800.0)));

            let mut ctx = PaintCtx::new(Point::ZERO, Size::new(400.0, 800.0));
            let mut scene = RecordingScene::default();
            host.paint(&mut ctx, &mut scene);
            scene.transforms[0].translation().y
        }

        // At the very start of Enter (shown == 0), the slide offset is at its
        // full magnitude — sign alone tells top from bottom.
        let bottom_dy = early_enter_dy(ToastAnchor::BottomCenter);
        let top_dy = early_enter_dy(ToastAnchor::TopCenter);
        assert!(
            bottom_dy > 0.0,
            "a bottom anchor rises from below (positive dy): {bottom_dy}"
        );
        assert!(
            top_dy < 0.0,
            "a top anchor drops from above (negative dy): {top_dy}"
        );
    }

    // ---- Typeface: the message's family follows its type-scale role -------

    #[cfg(feature = "bundled-fonts")]
    fn saved(_: &mut ()) -> ToastView {
        toast("Saved")
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_message_paints_in_its_role_face_under_the_glyph_theme() {
        // Before the message opted into a type-scale role it painted `Text`'s
        // system family here — `Face::Other` — beside the catalog's own
        // IBM Plex Mono.
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(saved, crate::baseline(), Size::new(400.0, 200.0));
        assert_eq!(faces, [Face::PlexMono]);
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_message_follows_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(saved, Size::new(400.0, 200.0));
        assert_eq!(before, [Face::PlexMono]);
        assert_eq!(after, [Face::SpaceMono]);
    }

    #[test]
    fn the_string_host_holds_exactly_2_4_s_and_still_takes_no_input() {
        use frust::authoring::{
            EventCtx, EventResult, InputEvent, KeyEvent, Modifiers, PointerButton, PointerEvent,
        };
        use std::any::Any;

        let mut host = build_host(vec!["hi".to_string()]);
        let (enter, exit) = resolve_timings(false);
        let phase = |h: &ToastHostWidget| h.active.as_ref().unwrap().timeline.phase;
        host.advance(ft_ms(0.0), enter, exit);
        host.advance(ft_ms(300.0), enter, exit);
        assert_eq!(phase(&host), ToastPhase::Hold);
        host.advance(ft_ms(300.0 + 2399.0), enter, exit);
        assert_eq!(phase(&host), ToastPhase::Hold, "1 ms short of 2.4 s");
        host.advance(ft_ms(300.0 + 2400.0), enter, exit);
        assert_eq!(phase(&host), ToastPhase::Exit, "exactly 2.4 s");

        let mut state = ();
        let state_any: &mut dyn Any = &mut state;
        let mut ectx = EventCtx::new(state_any, Point::ZERO, Size::new(400.0, 800.0));
        for ev in [
            InputEvent::Pointer(PointerEvent {
                phase: PointerPhase::Down,
                position: Point::new(200.0, 780.0),
                button: PointerButton::Primary,
            }),
            InputEvent::Key(KeyEvent {
                key: Key::Named(NamedKey::Escape),
                modifiers: Modifiers::default(),
                repeat: false,
            }),
        ] {
            assert_eq!(host.event(&mut ectx, &ev), EventResult::Ignored);
        }
    }

    // ---- Typed host: toast_host_with --------------------------------------

    mod typed {
        use super::*;
        use crate::test_support::{ProbeHits, probe};
        use frust::authoring::text::TextContext;
        use frust::authoring::{
            DiscardScene, Modifiers, Node, NodeId, PaintOutcome, PointerButton, PointerEvent,
        };
        use frust_core::RenderRoot;

        const SIZE: Size = Size::new(400.0, 800.0);

        #[derive(Default)]
        struct App {
            live: Vec<String>,
            message: String,
            dismissed: Vec<(String, ToastDismiss)>,
            presses: Vec<String>,
        }

        /// `spec` keyed `id`, logged and removed from the list on dismissal.
        fn controlled(id: &str, spec: ToastSpec<App>) -> ToastSpec<App> {
            let id = id.to_string();
            spec.id(id.clone()).on_dismiss(move |app: &mut App, why| {
                app.dismissed.push((id.clone(), why));
                app.live.retain(|l| *l != id);
            })
        }

        fn press(label: &'static str) -> impl Fn(&mut App) + 'static {
            move |app: &mut App| app.presses.push(label.to_string())
        }

        fn pointer(phase: PointerPhase, position: Point) -> InputEvent {
            InputEvent::Pointer(PointerEvent {
                phase,
                position,
                button: PointerButton::Primary,
            })
        }

        fn key(named: NamedKey) -> InputEvent {
            InputEvent::Key(KeyEvent {
                key: Key::Named(named),
                modifiers: Modifiers::default(),
                repeat: false,
            })
        }

        /// Records rounded fills and stroked path colours.
        #[derive(Default)]
        struct Ink {
            rrects: Vec<(Size, f64, Color)>,
            strokes: Vec<Color>,
        }

        impl PaintScene for Ink {
            fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
            fn draw_text(&mut self, _o: Point, _t: &str) {}
            fn fill_rounded_rect(&mut self, _o: Point, s: Size, radius: f64, color: Color) {
                self.rrects.push((s, radius, color));
            }
            fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, brush: &Brush) {
                if let Brush::Solid(c) = brush {
                    self.strokes.push(*c);
                }
            }
        }

        /// A shell over one root: rebuild, layout and paint per frame.
        struct Rig<V: View<App>> {
            root: RenderRoot<App, V>,
            logic: Box<dyn FnMut(&mut App) -> V>,
            app: App,
            tcx: TextContext,
            size: Size,
        }

        impl<V: View<App>> Rig<V> {
            fn new(live: &[&str], size: Size, logic: impl FnMut(&mut App) -> V + 'static) -> Self {
                let app = App {
                    live: live.iter().map(|s| s.to_string()).collect(),
                    ..App::default()
                };
                Rig {
                    root: RenderRoot::new(),
                    logic: Box::new(logic),
                    app,
                    tcx: TextContext::new(),
                    size,
                }
            }

            fn frame_into(&mut self, ms: f64, scene: &mut dyn PaintScene) -> PaintOutcome {
                self.root.rebuild(&mut self.logic, &mut self.app);
                self.root
                    .layout_with_text(self.size, &mut self.tcx as &mut dyn Any);
                self.root.paint(scene, ft_ms(ms))
            }

            fn frame(&mut self, ms: f64) -> PaintOutcome {
                self.frame_into(ms, &mut DiscardScene)
            }

            fn send(&mut self, event: InputEvent) {
                self.root.event(&mut self.app, &event);
            }

            fn tap(&mut self, at: Point) {
                self.send(pointer(PointerPhase::Down, at));
                self.send(pointer(PointerPhase::Up, at));
            }

            fn node(&self, role: Role, label: &str) -> (NodeId, Node) {
                self.root
                    .semantics()
                    .nodes
                    .into_iter()
                    .find(|(_, n)| n.role() == role && n.label() == Some(label))
                    .unwrap_or_else(|| panic!("a {role:?} node labelled {label}"))
            }

            fn centre(&self, role: Role, label: &str) -> Point {
                let b = self.node(role, label).1.bounds().expect("bounds");
                Point::new((b.x0 + b.x1) / 2.0, (b.y0 + b.y1) / 2.0)
            }

            /// Settle the first toast into its hold (enter is 220 ms).
            fn settle(&mut self) {
                self.frame(0.0);
                self.frame(300.0);
            }
        }

        impl Rig<GlyphToastHostView<App>> {
            fn host(&self) -> &GlyphToastHostWidget {
                let id = self.root.root_id().expect("built");
                let pod = self.root.tree().pod(id).expect("root pod");
                (pod.widget() as &dyn Any)
                    .downcast_ref()
                    .expect("the root is the typed host")
            }

            fn phase(&self, i: usize) -> ToastPhase {
                self.host().entries[i].timeline.phase
            }
        }

        type HostRig = Rig<GlyphToastHostView<App>>;

        fn host_rig_with(
            live: &[&str],
            size: Size,
            host: impl Fn(Vec<ToastSpec<App>>) -> GlyphToastHostView<App> + 'static,
            make: impl Fn(&App, &str) -> ToastSpec<App> + 'static,
        ) -> HostRig {
            Rig::new(live, size, move |app: &mut App| {
                let specs = app.live.iter().map(|id| controlled(id, make(app, id)));
                host(specs.collect())
            })
        }

        fn host_rig(
            live: &[&str],
            make: impl Fn(&App, &str) -> ToastSpec<App> + 'static,
        ) -> HostRig {
            host_rig_with(live, SIZE, toast_host_with::<App>, make)
        }

        fn deploy(_: &App, _: &str) -> ToastSpec<App> {
            toast_spec("Deploy?")
                .sticky()
                .action("Open", press("Open"))
                .primary_action("Approve", press("Approve"))
        }

        #[test]
        fn a_spec_with_a_5_s_duration_holds_5_s_then_reports_timeout() {
            let mut rig = host_rig(&["a"], |_, _| {
                toast_spec("Saved").duration(Duration::from_secs(5))
            });
            rig.settle();
            for t in [2000.0, 4000.0, 5299.0] {
                rig.frame(t);
            }
            assert_eq!(rig.phase(0), ToastPhase::Hold, "4.999 s held");
            rig.frame(5300.0);
            assert_eq!(rig.phase(0), ToastPhase::Exit, "5 s held");
            rig.frame(5350.0);
            assert_eq!(
                rig.app.dismissed,
                [("a".to_string(), ToastDismiss::Timeout)]
            );
            assert!(rig.app.live.is_empty());
            assert!(rig.host().entries[0].frozen, "removed, still exiting");
        }

        #[test]
        fn a_sticky_toast_never_times_out_and_requests_no_frames_at_rest() {
            let mut rig = host_rig(&["a"], |_, _| toast_spec("Waiting").sticky());
            rig.settle();
            let rest = rig.frame(400.0);
            assert!(!rest.needs_frame, "nothing moves at rest");
            rig.frame(600_000.0);
            assert_eq!(rig.phase(0), ToastPhase::Hold);
            assert!(rig.app.dismissed.is_empty());
        }

        #[test]
        fn an_action_runs_its_callback_and_dismisses_with_action() {
            let mut rig = host_rig(&["a"], deploy);
            rig.settle();
            let open = rig.centre(Role::Button, "Open");
            rig.tap(open);
            assert_eq!(rig.app.presses, ["Open"]);
            assert_eq!(rig.app.dismissed, [("a".to_string(), ToastDismiss::Action)]);
            // The removal plays the exit, then the entry is dropped.
            rig.frame(350.0);
            assert!(rig.host().entries[0].frozen);
            rig.frame(600.0);
            rig.frame(650.0);
            assert!(rig.host().entries.is_empty());
        }

        #[test]
        fn keep_open_on_action_runs_the_callback_and_stays() {
            let mut rig = host_rig(&["a"], |app, id| deploy(app, id).keep_open_on_action());
            rig.settle();
            let approve = rig.centre(Role::Button, "Approve");
            rig.tap(approve);
            rig.frame(350.0);
            rig.tap(approve);
            assert_eq!(rig.app.presses, ["Approve", "Approve"]);
            assert!(rig.app.dismissed.is_empty());
            assert_eq!(rig.phase(0), ToastPhase::Hold);
        }

        #[test]
        fn the_close_affordance_dismisses_with_user() {
            let mut rig = host_rig(&["a"], deploy);
            rig.settle();
            let close = rig.centre(Role::Button, "Dismiss");
            rig.tap(close);
            assert!(rig.app.presses.is_empty());
            assert_eq!(rig.app.dismissed, [("a".to_string(), ToastDismiss::User)]);
        }

        #[test]
        fn hovering_the_card_pauses_its_hold() {
            let mut rig = host_rig(&["a"], |_, _| {
                toast_spec("Saved").duration(Duration::from_secs(1))
            });
            rig.settle();
            let card = rig.centre(Role::Status, "Saved");
            rig.send(pointer(PointerPhase::Move, card));
            for t in [800.0, 1300.0, 1800.0, 2300.0] {
                rig.frame(t);
            }
            assert_eq!(rig.phase(0), ToastPhase::Hold, "2 s over a 1 s hold");
            rig.send(pointer(PointerPhase::Move, Point::new(5.0, 5.0)));
            rig.frame(2400.0);
            rig.frame(2500.0);
            rig.frame(3400.0);
            assert_eq!(
                rig.phase(0),
                ToastPhase::Hold,
                "the clock resumed from zero"
            );
            rig.frame(3500.0);
            assert_eq!(rig.phase(0), ToastPhase::Exit);
        }

        #[test]
        fn the_same_id_across_rebuilds_keeps_its_timer() {
            let mut rig = host_rig(&["a"], |app, _| {
                toast_spec(app.message.clone()).duration(Duration::from_secs(1))
            });
            rig.app.message = "first".to_string();
            rig.settle();
            rig.frame(800.0);
            rig.app.message = "second".to_string();
            rig.frame(1000.0);
            assert_eq!(rig.host().entries.len(), 1);
            assert_eq!(rig.phase(0), ToastPhase::Hold, "700 ms in, not restarted");
            rig.node(Role::Status, "second");
            rig.frame(1300.0);
            assert_eq!(rig.phase(0), ToastPhase::Exit, "1 s since the first enter");
        }

        #[test]
        fn removing_an_entry_plays_its_exit() {
            let mut rig = host_rig(&["a"], |_, _| toast_spec("Saved").sticky());
            rig.settle();
            rig.app.live.clear();
            rig.frame(400.0);
            let entry = &rig.host().entries[0];
            assert!(entry.frozen);
            assert_eq!(entry.timeline.phase, ToastPhase::Exit);
            let mut scene = RecordingScene::default();
            rig.frame_into(475.0, &mut scene);
            let alpha = scene.layers[0].2;
            assert!(alpha > 0.0 && alpha < 1.0, "mid-exit: {alpha}");
            rig.frame(700.0);
            rig.frame(750.0);
            assert!(rig.host().entries.is_empty());
            assert!(
                rig.app.dismissed.is_empty(),
                "the app's own removal reports nothing"
            );
        }

        #[test]
        fn max_visible_2_stacks_the_newest_nearest_the_edge() {
            let mut rig = host_rig_with(
                &["a", "b"],
                SIZE,
                |specs| toast_host_with(specs).max_visible(2),
                |_, id| toast_spec(format!("toast {id}")).sticky(),
            );
            rig.settle();
            let host = rig.host();
            assert_eq!(host.entries.len(), 2);
            let (older, newer) = (&host.entries[0].pod, &host.entries[1].pod);
            let newer_bottom = newer.origin().y + newer.size().height;
            assert!((newer_bottom - (SIZE.height - EDGE_MARGIN)).abs() < 1e-6);
            let older_bottom = older.origin().y + older.size().height;
            assert!((older_bottom - (newer.origin().y - STACK_GAP)).abs() < 1e-6);
            assert!(rig.app.dismissed.is_empty());
        }

        #[test]
        fn a_toast_past_max_visible_is_replaced() {
            let mut rig = host_rig(&["a"], |_, id| toast_spec(format!("toast {id}")).sticky());
            rig.settle();
            rig.app.live.push("b".to_string());
            rig.frame(400.0);
            assert_eq!(
                rig.app.dismissed,
                [("a".to_string(), ToastDismiss::Replaced)]
            );
            assert_eq!(rig.app.live, ["b"]);
        }

        #[test]
        fn tab_reaches_an_action_and_enter_activates_it() {
            let mut rig = host_rig(&["a"], deploy);
            rig.settle();
            rig.send(key(NamedKey::Tab));
            assert!(rig.root.is_focus_active(), "a Tab stop inside the card");
            rig.send(key(NamedKey::Enter));
            assert_eq!(rig.app.presses, ["Open"]);
            assert_eq!(rig.app.dismissed, [("a".to_string(), ToastDismiss::Action)]);
        }

        #[test]
        fn escape_inside_a_dismissible_card_dismisses_it() {
            let mut rig = host_rig(&["a"], deploy);
            rig.settle();
            rig.send(key(NamedKey::Tab));
            rig.send(key(NamedKey::Escape));
            assert!(rig.app.presses.is_empty());
            assert_eq!(rig.app.dismissed, [("a".to_string(), ToastDismiss::User)]);

            // A timed toast is not dismissible by default: Escape passes on.
            let mut rig = host_rig(&["a"], |_, _| {
                toast_spec("Saved").action("Undo", press("Undo"))
            });
            rig.settle();
            rig.send(key(NamedKey::Tab));
            rig.send(key(NamedKey::Escape));
            assert!(rig.app.dismissed.is_empty());
        }

        #[test]
        fn the_body_is_laid_out_in_its_inset_box() {
            let hits = Rc::new(ProbeHits::default());
            let probe_hits = hits.clone();
            let mut rig = host_rig(&["a"], move |_, _| {
                toast_spec("Logs")
                    .title("Build")
                    .sticky()
                    .body(probe(120.0, 30.0, &probe_hits))
            });
            rig.settle();
            let card = card(&rig.host().entries[0].pod).expect("a card");
            let body = card.body.as_ref().expect("a body pod");
            let r = card.body_box.expect("an inset box");
            assert_eq!(body.size(), Size::new(120.0, 30.0));
            assert_eq!(
                body.origin(),
                Point::new(r.x0 + BODY_PAD_X, r.y0 + BODY_PAD_Y)
            );
            assert_eq!(r.height(), 30.0 + 2.0 * BODY_PAD_Y);
            assert_eq!(r.x0, CARD_PAD_X);
            assert!(hits.paints.get() > 0);
        }

        #[test]
        fn a_400_wide_card_is_400_wide_and_clamped_to_the_room() {
            for (host_w, expected) in [(800.0, 400.0), (300.0, 300.0 - 2.0 * EDGE_MARGIN)] {
                let mut rig = host_rig_with(
                    &["a"],
                    Size::new(host_w, 600.0),
                    |specs| toast_host_with(specs).width(400.0),
                    |_, _| toast_spec("Saved").sticky(),
                );
                rig.settle();
                assert_eq!(rig.host().entries[0].pod.size().width, expected);
            }
            let mut rig = host_rig(&["a"], |_, _| toast_spec("Saved").sticky());
            rig.settle();
            assert!(
                rig.host().entries[0].pod.size().width < 300.0,
                "content-sized"
            );
        }

        #[test]
        fn the_primary_action_is_filled_and_the_others_outlined() {
            let mut rig = host_rig(&["a"], |_, _| {
                toast_spec("Deploy?")
                    .sticky()
                    .action("Logs", press("Logs"))
                    .action("Later", press("Later"))
                    .primary_action("Approve", press("Approve"))
            });
            rig.settle();
            let mut ink = Ink::default();
            rig.frame_into(400.0, &mut ink);
            let button =
                |(s, r, _): &&(Size, f64, Color)| *r == BUTTON_RADIUS && s.height == BUTTON_HEIGHT;
            let filled: Vec<Color> = ink.rrects.iter().filter(button).map(|f| f.2).collect();
            assert_eq!(filled, [FALLBACK_PLAIN], "one accent fill");
            let outlines = ink
                .strokes
                .iter()
                .filter(|c| **c == FALLBACK_OUTLINE)
                .count();
            assert_eq!(outlines, 2, "two outlined actions");
        }

        #[test]
        fn a_tap_outside_the_cards_reaches_the_content_below() {
            let hits = Rc::new(ProbeHits::default());
            let below = hits.clone();
            let mut rig = Rig::new(&["a"], SIZE, move |app: &mut App| {
                let specs: Vec<_> = app
                    .live
                    .iter()
                    .map(|id| controlled(id, toast_spec("Saved").sticky()))
                    .collect();
                frust::stack()
                    .child(probe(SIZE.width, SIZE.height, &below))
                    .child(toast_host_with(specs))
            });
            rig.settle();
            rig.tap(Point::new(200.0, 100.0));
            assert_eq!(hits.taps.get(), 1, "outside the card");
            let b = rig.node(Role::Status, "Saved").1.bounds().expect("bounds");
            rig.tap(Point::new(b.x0 + 4.0, (b.y0 + b.y1) / 2.0));
            assert_eq!(hits.downs.get(), 1, "the card stops a press on itself");
        }

        #[test]
        fn semantics_publish_the_card_and_clickable_bounded_buttons() {
            let mut rig = host_rig(&["a"], |_, _| {
                toast_spec("Disk full")
                    .title("Backup")
                    .variant(ToastVariant::Error)
                    .sticky()
                    .action("Open", press("Open"))
            });
            rig.settle();
            let (_, alert) = rig.node(Role::Alert, "Backup");
            assert_eq!(alert.description(), Some("Disk full"));

            let (id, open) = rig.node(Role::Button, "Open");
            assert!(open.supports_action(Action::Click));
            let b = open.bounds().expect("bounds");
            let entry = &rig.host().entries[0];
            let pod = &card(&entry.pod).expect("a card").buttons[0];
            let at = entry.pod.origin() + pod.origin().to_vec2();
            assert_eq!((b.x0, b.y0), (at.x, at.y), "the button's own hit rect");
            assert_eq!(
                (b.x1 - b.x0, b.y1 - b.y0),
                (pod.size().width, BUTTON_HEIGHT)
            );
            let (_, close) = rig.node(Role::Button, "Dismiss");
            let c = close.bounds().expect("bounds");
            assert_eq!((c.x1 - c.x0, c.y1 - c.y0), (CLOSE_SIZE, CLOSE_SIZE));

            rig.root
                .perform_accessibility_action(&mut rig.app, id, Action::Click);
            assert_eq!(rig.app.presses, ["Open"]);
            assert_eq!(rig.app.dismissed, [("a".to_string(), ToastDismiss::Action)]);

            let mut rig = host_rig(&["a"], |_, _| toast_spec("Saved").sticky());
            rig.settle();
            rig.node(Role::Status, "Saved");
            let (close, _) = rig.node(Role::Button, "Dismiss");
            rig.root
                .perform_accessibility_action(&mut rig.app, close, Action::Click);
            assert_eq!(rig.app.dismissed, [("a".to_string(), ToastDismiss::User)]);
        }

        #[test]
        fn a_held_press_is_dropped_when_the_action_count_changes() {
            let mut rig = host_rig(&["a"], |app, _| {
                let spec = toast_spec("Deploy?").sticky();
                let spec = if app.message == "more" {
                    spec.action("Logs", press("Logs"))
                } else {
                    spec
                };
                spec.action("Open", press("Open"))
            });
            rig.settle();
            let open = rig.centre(Role::Button, "Open");
            rig.send(pointer(PointerPhase::Down, open));
            rig.app.message = "more".to_string();
            rig.frame(400.0);
            rig.send(pointer(PointerPhase::Up, open));
            assert!(
                rig.app.presses.is_empty(),
                "no action fires from a stale press"
            );
        }

        #[test]
        fn a_held_press_is_dropped_when_its_action_is_swapped_in_place() {
            let mut rig = host_rig(&["a"], |app, _| {
                let label = if app.message == "swap" {
                    "Logs"
                } else {
                    "Open"
                };
                toast_spec("Deploy?").sticky().action(label, press(label))
            });
            rig.settle();
            let open = rig.centre(Role::Button, "Open");
            rig.send(pointer(PointerPhase::Down, open));
            rig.app.message = "swap".to_string();
            rig.frame(400.0);
            rig.node(Role::Button, "Logs");
            rig.send(pointer(PointerPhase::Up, open));
            assert!(
                rig.app.presses.is_empty(),
                "no action fires from a press on the replaced one"
            );
            assert!(rig.app.dismissed.is_empty());
        }

        /// An unkeyed `Saved` toast held 1 s, logged as `tag` and removed
        /// from the list on dismissal.
        fn unkeyed(tag: &str) -> ToastSpec<App> {
            let tag = tag.to_string();
            toast_spec("Saved")
                .duration(Duration::from_secs(1))
                .on_dismiss(move |app: &mut App, why| {
                    app.dismissed.push((tag.clone(), why));
                    app.live.retain(|l| *l != tag);
                })
        }

        /// Push `b` over a held `a` (same text), then play B out: B keeps
        /// its own entry and timer while A's replaced entry exits.
        fn replace_a_duplicate(mut rig: HostRig) {
            rig.settle();
            rig.app.live.push("b".to_string());
            rig.frame(400.0);
            assert_eq!(
                rig.app.dismissed,
                [("a".to_string(), ToastDismiss::Replaced)]
            );
            assert_eq!(rig.app.live, ["b"]);
            for t in [500.0, 700.0, 1000.0, 1500.0, 1699.0] {
                rig.frame(t);
                let live: Vec<_> = rig.host().entries.iter().filter(|e| e.live()).collect();
                assert_eq!(live.len(), 1, "B stays visible at {t}");
                assert!(!live[0].dismissed);
            }
            rig.node(Role::Status, "Saved");
            assert_eq!(rig.host().entries.len(), 1, "A's exit has ended");
            assert_eq!(rig.phase(0), ToastPhase::Hold, "B's timer kept");
            rig.frame(1700.0);
            assert_eq!(rig.phase(0), ToastPhase::Exit, "1 s after B's enter");
            for t in [1800.0, 1900.0, 2000.0, 2100.0] {
                rig.frame(t);
            }
            assert_eq!(
                rig.app.dismissed,
                [
                    ("a".to_string(), ToastDismiss::Replaced),
                    ("b".to_string(), ToastDismiss::Timeout),
                ]
            );
            assert!(rig.host().entries.is_empty(), "no entry outlives its exit");
        }

        #[test]
        fn a_replaced_unkeyed_duplicate_never_takes_over_the_live_one() {
            let rig = Rig::new(&["a"], SIZE, |app: &mut App| {
                toast_host_with(app.live.iter().map(|tag| unkeyed(tag)).collect())
            });
            replace_a_duplicate(rig);
        }

        #[test]
        fn a_replaced_keyed_toast_hands_over_as_before() {
            let rig = host_rig(&["a"], |_, _| {
                toast_spec("Saved").duration(Duration::from_secs(1))
            });
            replace_a_duplicate(rig);
        }

        #[test]
        fn an_unkeyed_toast_left_in_the_list_is_not_replayed() {
            let mut rig = Rig::new(&["a"], SIZE, |app: &mut App| {
                let specs = app
                    .live
                    .iter()
                    .map(|_| toast_spec("Saved").duration(Duration::from_secs(1)));
                toast_host_with(specs.collect())
            });
            rig.settle();
            for t in [1000.0, 1300.0, 1400.0, 1500.0, 2000.0] {
                rig.frame(t);
            }
            assert_eq!(rig.host().entries.len(), 1);
            assert_eq!(rig.phase(0), ToastPhase::Done, "spent, not restarted");
        }

        #[test]
        fn fewer_duplicates_drop_the_spent_then_the_oldest() {
            let k = |text: &str| ToastKey {
                named: false,
                text: text.to_string(),
            };
            let (s, x) = (k("s"), k("x"));
            let prev = [s.clone(), x.clone(), s.clone(), s.clone()];
            let next = [x.clone(), s.clone()];
            let spent = [false, false, true, false];
            assert_eq!(
                match_positions(&prev, &spent, &next),
                [None, Some(0), None, Some(1)]
            );
            let unchanged = match_positions(&prev, &spent, &prev);
            assert_eq!(unchanged, [Some(0), Some(1), Some(2), Some(3)]);
            let grown = [s.clone(), x, s.clone()];
            let grown = match_positions(std::slice::from_ref(&s), &[true], &grown);
            assert_eq!(grown, [Some(0)], "a new duplicate gets a new entry");
        }

        #[test]
        fn a_non_baseline_theme_colours_the_card_and_its_buttons() {
            let paint = |theme: Option<Theme>| {
                let mut rig = host_rig(&["a"], |_, _| {
                    toast_spec("Deploy?")
                        .sticky()
                        .primary_action("Approve", press("Approve"))
                });
                if let Some(theme) = theme {
                    rig.root.set_theme(Box::new(theme));
                }
                rig.settle();
                let mut ink = Ink::default();
                rig.frame_into(400.0, &mut ink);
                ink
            };
            let neutral = Theme::neutral();
            let (themed, plain) = (paint(Some(neutral.clone())), paint(None));
            let surface = |ink: &Ink| {
                ink.rrects
                    .iter()
                    .find(|f| f.1 == CARD_RADIUS)
                    .expect("card")
                    .2
            };
            assert_eq!(surface(&themed), neutral.scheme().surface_container_highest);
            assert_eq!(surface(&plain), FALLBACK_SURFACE);
            let fill = |ink: &Ink| {
                let f = ink
                    .rrects
                    .iter()
                    .find(|f| f.1 == BUTTON_RADIUS && f.0.height == BUTTON_HEIGHT);
                f.expect("the primary fill").2
            };
            assert_eq!(fill(&themed), neutral.scheme().primary);
            assert_eq!(fill(&plain), FALLBACK_PLAIN);
            assert_ne!(fill(&themed), fill(&plain));
        }
    }
}
