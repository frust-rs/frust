//! Glyph **docked panel**: an inspector-style panel pinned to one edge of a
//! row and part of its layout, not a modal page ([`crate::side_sheet`] is the
//! modal one).
//!
//! [`glyph_docked`] lays `content` and `panel` out side by side. In
//! [`GlyphDockMode::Push`] the panel sits beside the content, which narrows; in
//! [`GlyphDockMode::Overlay`] it lies over the content's edge (an inner-side
//! hairline plus a soft shadow) and the content keeps its full width. A Push
//! row too narrow to leave [`min_content_width`](GlyphDockedView::min_content_width)
//! beside the panel falls back to Overlay, behind a scrim when
//! [`on_request_close`](GlyphDockedView::on_request_close) is set, so it stays
//! usable on a phone.
//!
//! Both children stay mounted, open or closed. The panel's extent is an
//! `animated_size` box (the theme's spatial spring, a snap under
//! `reduce_motion`) read in `layout`; the panel itself is laid out at its full
//! width, aligned to its docking edge and revealed by a clip to that extent, so
//! it never reflows mid-animation. A width change glides the extent either
//! way; while it shrinks, the strip past the narrower panel is bare surface.
//! At extent 0 the panel takes no input and is left out of focus traversal and
//! semantics.
//!
//! Push, and Overlay without a scrim, are non-modal: the content stays
//! interactive and Escape does nothing. A scrim (an explicit
//! [`scrim`](GlyphDockedView::scrim) or the narrow fallback's) is a barrier
//! only when a close request can be delivered, so it exists only while
//! [`on_request_close`](GlyphDockedView::on_request_close) is set: without one
//! the panel overlays the content's edge with no scrim, the content outside it
//! stays interactive, in focus traversal and in semantics, and Escape does
//! nothing. With a scrim, a scrim tap and Escape call `on_request_close`, and
//! the content takes no pointer or focus-routed input (keys, text, edit
//! commands; even a content control that still holds focus gets none) and is
//! left out of traversal and semantics. The scrim gates its input on its own
//! visibility, never on `open` alone. The panel publishes a `Role::Region`
//! landmark labelled by [`semantics_label`](GlyphDockedView::semantics_label).

use std::rc::Rc;
use std::time::Duration;

use frust::authoring::{
    Action, AnyView, AppearFocus, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedCallback,
    EventCtx, EventResult, InputEvent, Key, LayoutCtx, NamedKey, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, Role, SemanticsCtx, View, Widget,
};
use frust::motion::{AnimatedSizeView, animated_size};
use frust::{Curve, SizedBox, SizedBoxView, Theme, Timing};
use kurbo::{Point, Rect, Size};
use peniko::Color;

use crate::press::presses;

/// The panel's default width, in logical px.
pub const GLYPH_DOCKED_PANEL_WIDTH: f64 = 320.0;
/// The default width a Push row must leave the content beside the panel
/// before it falls back to an overlay with a scrim, in logical px.
pub const GLYPH_DOCKED_MIN_CONTENT_WIDTH: f64 = 320.0;

/// Scrim opacity at full open — the catalog's modal-barrier weight
/// ([`crate::side_sheet`]'s `SCRIM_ALPHA`).
const SCRIM_ALPHA: f32 = 0.6;
/// Scrim weight at or below which it is gone: it neither paints nor takes
/// input (`docs/REVIEW_FOCUS.md`'s barrier rule).
const BARRIER_EPSILON: f32 = 1e-3;
/// Divider, border and header-rule thickness (`--border` = 1px).
const HAIRLINE: f64 = 1.0;
/// Header row insets: side sheet's leading inset horizontally.
const HEADER_PAD_X: f64 = 16.0;
const HEADER_PAD_Y: f64 = 10.0;
/// The header band's floor: the 44px minimum touch target.
const HEADER_MIN_HEIGHT: f64 = 44.0;
/// The scrim's accessibility button label.
const CLOSE_LABEL: &str = "Close panel";

/// Unthemed fallbacks, matching [`crate::side_sheet`]: panel surface
/// (`bg-raised`, themed `surface_container_high`), overlay border
/// (`border-bright`, themed `outline`), divider (`--border`, themed
/// `outline_variant`) and scrim (themed `scrim`).
const CONTAINER: Color = Color::from_rgb8(0x1e, 0x24, 0x30);
const BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);
const DIVIDER: Color = Color::from_rgb8(0x2a, 0x2d, 0x33);
const SCRIM: Color = Color::from_rgb8(0x00, 0x00, 0x00);
/// Unthemed overlay shadow: Glyph dark elevation level 3 (8px cast, 20px
/// blur, black at 0.30). Themed, `elevation.level3`.
const SHADOW_CAST: f64 = 8.0;
const SHADOW_BLUR: f64 = 20.0;
const SHADOW_ALPHA: f32 = 0.30;

fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// A finite, non-negative extent; anything else reads as `0`.
fn sanitize(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// The paint inks, resolved before the paint context is handed to children.
struct Inks {
    container: Color,
    border: Color,
    divider: Color,
    scrim: Color,
    /// `(cast, blur std-dev, colour)`.
    shadow: (f64, f64, Color),
}

impl Inks {
    fn resolve(theme: Option<&Theme>) -> Self {
        match theme {
            Some(t) => {
                let s = t.scheme();
                let shadow = t.elevation.level3.shadow(t.brightness);
                Self {
                    container: s.surface_container_high,
                    border: s.outline,
                    divider: s.outline_variant,
                    scrim: s.scrim,
                    shadow: (
                        shadow.y_offset,
                        shadow.blur_std_dev,
                        with_alpha(s.shadow, shadow.color_alpha),
                    ),
                }
            }
            None => Self {
                container: CONTAINER,
                border: BORDER,
                divider: DIVIDER,
                scrim: SCRIM,
                shadow: (SHADOW_CAST, SHADOW_BLUR, with_alpha(SCRIM, SHADOW_ALPHA)),
            },
        }
    }
}

/// The edge the panel is docked to. `Leading` is the left edge and `Trailing`
/// the right, whatever the text direction (as [`crate::GlyphSheetSide`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlyphDockSide {
    /// The right edge.
    #[default]
    Trailing,
    /// The left edge.
    Leading,
}

/// How the panel shares the row with the content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlyphDockMode {
    /// The panel sits beside the content, which narrows.
    #[default]
    Push,
    /// The panel lies over the content's edge; the content keeps its width.
    Overlay,
}

/// The inputs `layout` reads, compared as one on rebuild.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DockConfig {
    side: GlyphDockSide,
    open: bool,
    width: f64,
    mode: GlyphDockMode,
    scrim: bool,
    min_content_width: f64,
    animate: bool,
    /// A controlled open fraction, already clamped to `0.0..=1.0`.
    progress: Option<f64>,
}

impl DockConfig {
    /// The extent the panel is heading for: `progress * min(width, row_w)`
    /// while a progress is set (the extent layout shows, `row_w` being the
    /// row's width as of the last layout, infinite before the first), else
    /// `width` when open and 0 when closed.
    fn target(&self, row_w: f64) -> f64 {
        match self.progress {
            Some(p) => p * self.width.min(row_w),
            None if self.open => self.width,
            None => 0.0,
        }
    }
}

/// The view driving the panel's extent: an empty `animated_size` box. Without
/// animation a zero-length timing lands it on its first paint.
type ExtentView<State> = AnimatedSizeView<State, SizedBoxView<State>>;

fn extent_view<State: 'static>(config: &DockConfig, row_w: f64) -> ExtentView<State> {
    extent_view_to(config, config.target(row_w))
}

/// [`extent_view`] aimed at an explicit `target` extent.
fn extent_view_to<State: 'static>(config: &DockConfig, target: f64) -> ExtentView<State> {
    let view = animated_size(SizedBox(None, None)).width(target);
    // A controlled progress tracks the finger, so the box lands on each value
    // at once; it then holds the last shown extent for the spring to leave
    // from when the progress is cleared.
    if config.animate && config.progress.is_none() {
        view
    } else {
        view.timing(Timing::Duration(Duration::ZERO, Curve::Linear))
    }
}

/// A declarative Glyph docked panel. See the [module docs](self).
pub struct GlyphDockedView<State: 'static> {
    content: AnyView<State>,
    panel: AnyView<State>,
    header: Option<AnyView<State>>,
    config: DockConfig,
    divider: bool,
    label: Option<String>,
    on_request_close: Option<OnRequestClose<State>>,
}

/// A view-held close request (erased to an [`ErasedCallback`] on build).
type OnRequestClose<State> = Rc<dyn Fn(&mut State)>;

/// Dock `panel` beside `content`: trailing, open, pushing, 320px wide by
/// default. See the [module docs](self).
pub fn glyph_docked<State: 'static>(
    content: impl View<State>,
    panel: impl View<State>,
) -> GlyphDockedView<State> {
    GlyphDockedView {
        content: AnyView::new(content),
        panel: AnyView::new(panel),
        header: None,
        config: DockConfig {
            side: GlyphDockSide::Trailing,
            open: true,
            width: GLYPH_DOCKED_PANEL_WIDTH,
            mode: GlyphDockMode::Push,
            scrim: false,
            min_content_width: GLYPH_DOCKED_MIN_CONTENT_WIDTH,
            animate: true,
            progress: None,
        },
        divider: true,
        label: None,
        on_request_close: None,
    }
}

/// PascalCase alias for [`glyph_docked`].
#[allow(non_snake_case)]
pub fn GlyphDocked<State: 'static>(
    content: impl View<State>,
    panel: impl View<State>,
) -> GlyphDockedView<State> {
    glyph_docked(content, panel)
}

impl<State: 'static> GlyphDockedView<State> {
    /// Dock the panel to `side` (default [`GlyphDockSide::Trailing`]).
    pub fn side(mut self, side: GlyphDockSide) -> Self {
        self.config.side = side;
        self
    }

    /// Whether the panel is open (default `true`). Controlled: the widget
    /// never flips it; a scrim tap or Escape asks through
    /// [`on_request_close`](Self::on_request_close).
    pub fn open(mut self, open: bool) -> Self {
        self.config.open = open;
        self
    }

    /// The panel's width in logical px (default [`GLYPH_DOCKED_PANEL_WIDTH`]),
    /// capped at the row's width. A change, wider or narrower, animates like
    /// opening does.
    pub fn width(mut self, width: f64) -> Self {
        self.config.width = sanitize(width);
        self
    }

    /// How the panel shares the row (default [`GlyphDockMode::Push`]).
    pub fn mode(mut self, mode: GlyphDockMode) -> Self {
        self.config.mode = mode;
        self
    }

    /// Dim the content under an Overlay panel behind a modal barrier; a tap on
    /// the dimmed content and Escape call
    /// [`on_request_close`](Self::on_request_close) (default `false`; ignored
    /// in Push mode, whose narrow fallback decides for itself). Without
    /// `on_request_close` no scrim shows, since nothing could close it, and the
    /// content stays interactive.
    pub fn scrim(mut self, scrim: bool) -> Self {
        self.config.scrim = scrim;
        self
    }

    /// The width a Push row must leave the content beside the panel (default
    /// [`GLYPH_DOCKED_MIN_CONTENT_WIDTH`]); a narrower row lays the panel over
    /// the content's edge instead, behind a scrim only when
    /// [`on_request_close`](Self::on_request_close) is set. Without it the
    /// content outside the panel stays interactive and Escape does nothing.
    pub fn min_content_width(mut self, width: f64) -> Self {
        self.config.min_content_width = sanitize(width);
        self
    }

    /// Called when the user asks to close the panel: a scrim tap or Escape
    /// while a scrim shows. Set `open(false)` in it to close. It is also what
    /// turns a scrim on: without it neither [`scrim`](Self::scrim) nor the
    /// narrow Push fallback raises one, so the content is never locked behind
    /// a barrier with no way out.
    pub fn on_request_close(mut self, f: impl Fn(&mut State) + 'static) -> Self {
        self.on_request_close = Some(Rc::new(f));
        self
    }

    /// The hairline between panel and content in Push mode (default `true`).
    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }

    /// A fixed row at the top of the panel, above a hairline; the panel view
    /// takes the height below it.
    pub fn header(mut self, header: impl View<State>) -> Self {
        self.header = Some(AnyView::new(header));
        self
    }

    /// Animate opening, closing and width changes (default `true`); `false`
    /// snaps them.
    pub fn animate(mut self, animate: bool) -> Self {
        self.config.animate = animate;
        self
    }

    /// Drive the open fraction directly, `0.0` closed to `1.0` fully open
    /// (default `None`: the panel follows [`open`](Self::open) with its
    /// animation). With `Some(p)`, `p` is clamped to `0.0..=1.0` and the panel
    /// extent is `p * min(width, row width)` (the extent layout shows, so
    /// clearing never jumps on a row narrower than `width`) with no
    /// animation; the scrim's
    /// alpha and its barrier follow `p` under the usual rules, Push mode
    /// narrows the content with it (with the
    /// [`min_content_width`](Self::min_content_width) fallback), and `open` is
    /// ignored for the extent. A non-finite value counts as `None`.
    ///
    /// While `Some`, a scrim tap and Escape do not call
    /// [`on_request_close`](Self::on_request_close): the gesture owns open and
    /// close until it clears the progress, after which they apply as usual.
    ///
    /// Clearing back to `None` animates from the extent last shown to the
    /// `open` target (a snap under `animate(false)` or reduce-motion), with no
    /// jump on the frame it is cleared.
    ///
    /// Intended wiring with `frust_widgets::edge_pan`: in `on_update` set the
    /// app's progress state to `Some(update.progress)`; in `on_end` set `open`
    /// from `end.progress >= 0.5 || end.velocity > threshold` (the threshold is
    /// the app's choice) and the progress state back to `None`; in `on_cancel`
    /// set it back to `None`. The release velocity is not used for the settle:
    /// the spring starts at rest from the extent the finger left.
    pub fn progress(mut self, progress: Option<f64>) -> Self {
        self.config.progress = progress
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 1.0));
        self
    }

    /// The panel region's accessibility label.
    pub fn semantics_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// A child slot, for routing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Content,
    Header,
    Panel,
}

const PARTS: [Part; 3] = [Part::Content, Part::Header, Part::Panel];

/// The retained widget for a [`GlyphDockedView`].
pub struct GlyphDockedWidget {
    content: ChildPod,
    panel: ChildPod,
    header: Option<ChildPod>,
    /// The `animated_size` box whose laid width is the panel's extent.
    extent: ChildPod,
    /// The row's width as of the last layout (infinite before the first), so
    /// a controlled progress targets the extent layout shows.
    row_w: f64,
    /// The extent the last layout showed while a progress was held, so
    /// clearing it leaves from what was on screen even when only the row's
    /// width moved since the box was last aimed.
    held_extent: f64,
    config: DockConfig,
    divider: bool,
    label: Option<String>,
    on_request_close: Option<ErasedCallback>,
    /// The panel lies over the content (Overlay, or the narrow fallback); as
    /// of the last layout, like every field below.
    overlaid: bool,
    scrim_on: bool,
    /// Open fraction, `0.0..=1.0`.
    progress: f64,
    /// The visible panel, local coordinates.
    panel_rect: Rect,
    /// The header band's height, its bottom hairline included (0 without one).
    header_band: f64,
    size: Size,
    /// A press on the scrim is in flight.
    scrim_captured: bool,
    /// Takes the focus session as a scrimmed panel opens, so Escape reaches it.
    appear: AppearFocus,
}

impl<State: 'static> View<State> for GlyphDockedView<State> {
    type Element = GlyphDockedWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphDockedWidget {
        GlyphDockedWidget {
            content: frust::authoring::build_child(&self.content, ctx),
            panel: frust::authoring::build_child(&self.panel, ctx),
            header: self
                .header
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            extent: frust::authoring::build_child(
                &extent_view::<State>(&self.config, f64::INFINITY),
                ctx,
            ),
            row_w: f64::INFINITY,
            held_extent: 0.0,
            config: self.config,
            divider: self.divider,
            label: self.label.clone(),
            on_request_close: self
                .on_request_close
                .as_ref()
                .map(frust::authoring::erase_callback),
            overlaid: false,
            scrim_on: false,
            progress: 0.0,
            panel_rect: Rect::ZERO,
            header_band: 0.0,
            size: Size::ZERO,
            scrim_captured: false,
            appear: AppearFocus::new(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphDockedWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = frust::authoring::rebuild_child(
            &prev.content,
            &self.content,
            &mut element.content,
            ctx,
        );
        flags |= frust::authoring::rebuild_child(&prev.panel, &self.panel, &mut element.panel, ctx);
        flags |= crate::slot::reconcile_view_slot(
            prev.header.as_ref(),
            self.header.as_ref(),
            &mut element.header,
            ctx,
        );
        if prev.config.progress.is_some() && self.config.progress.is_none() {
            // Clearing a held progress: the box's last value may predate a
            // row-only width change, so remount it settled at the extent
            // layout showed and let it leave from there.
            let held = extent_view_to::<State>(&prev.config, element.held_extent);
            frust::authoring::teardown_child(
                &extent_view::<State>(&prev.config, element.row_w),
                &mut element.extent,
                ctx,
            );
            element.extent = frust::authoring::build_child(&held, ctx);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            flags |= frust::authoring::rebuild_child(
                &held,
                &extent_view::<State>(&self.config, element.row_w),
                &mut element.extent,
                ctx,
            );
        } else {
            flags |= frust::authoring::rebuild_child(
                &extent_view::<State>(&prev.config, element.row_w),
                &extent_view::<State>(&self.config, element.row_w),
                &mut element.extent,
                ctx,
            );
        }
        if element.config != self.config {
            element.config = self.config;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        // Paint and semantics only.
        if element.divider != self.divider || element.label != self.label {
            element.divider = self.divider;
            element.label = self.label.clone();
            flags |= ChangeFlags::PAINT;
        }
        let had_close = element.on_request_close.is_some();
        element.on_request_close = self
            .on_request_close
            .as_ref()
            .map(frust::authoring::erase_callback);
        // Whether a scrim may show is decided in `layout`.
        if had_close != element.on_request_close.is_some() {
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut GlyphDockedWidget, ctx: &mut BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.content, &mut element.content, ctx);
        frust::authoring::teardown_child(&self.panel, &mut element.panel, ctx);
        if let (Some(v), Some(p)) = (&self.header, element.header.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        frust::authoring::teardown_child(
            &extent_view::<State>(&self.config, element.row_w),
            &mut element.extent,
            ctx,
        );
    }
}

impl GlyphDockedWidget {
    fn panel_shown(&self) -> bool {
        self.panel_rect.width() > 0.0 && self.panel_rect.height() > 0.0
    }

    /// The scrim is on screen, so it paints and swallows input.
    fn barrier_live(&self) -> bool {
        self.scrim_on && (self.progress as f32) > BARRIER_EPSILON
    }

    /// The scrim's hit rect: the row outside the visible panel.
    fn scrim_rect(&self) -> Rect {
        let r = self.panel_rect;
        match self.config.side {
            GlyphDockSide::Trailing => Rect::new(0.0, 0.0, r.x0, self.size.height),
            GlyphDockSide::Leading => Rect::new(r.x1, 0.0, self.size.width, self.size.height),
        }
    }

    /// Children in focus and semantics order: the panel first when leading.
    fn ordered(&self) -> [Part; 3] {
        match self.config.side {
            GlyphDockSide::Trailing => [Part::Content, Part::Header, Part::Panel],
            GlyphDockSide::Leading => [Part::Header, Part::Panel, Part::Content],
        }
    }

    /// The pod for `part` when it is reachable: content behind a live scrim
    /// and a collapsed panel are not.
    fn reachable(&self, part: Part) -> Option<&ChildPod> {
        match part {
            Part::Content => (!self.barrier_live()).then_some(&self.content),
            Part::Header => self.header.as_ref().filter(|_| self.panel_shown()),
            Part::Panel => self.panel_shown().then_some(&self.panel),
        }
    }

    fn pod_mut(&mut self, part: Part) -> Option<&mut ChildPod> {
        match part {
            Part::Content => Some(&mut self.content),
            Part::Header => self.header.as_mut(),
            Part::Panel => Some(&mut self.panel),
        }
    }

    /// Route `event` into one part; a focus claim through it ends every other
    /// part's link (`frust::authoring::route_event`'s rule).
    fn dispatch(&mut self, part: Part, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let Some(pod) = self.pod_mut(part) else {
            return EventResult::Ignored;
        };
        let (was, epoch) = (pod.is_focused(), pod.focus_epoch());
        let result = frust::authoring::route_event_single(pod, ctx, event);
        if pod.is_focused() && (!was || pod.focus_epoch() != epoch) {
            for other in PARTS.into_iter().filter(|p| *p != part) {
                if let Some(pod) = self.pod_mut(other)
                    && pod.is_focused()
                {
                    pod.set_focused(false);
                }
            }
        }
        result
    }

    fn request_close(&mut self, ctx: &mut EventCtx) {
        if let Some(on_request_close) = &mut self.on_request_close {
            on_request_close(ctx);
            ctx.request_redraw();
        }
    }

    /// End a panel capture the collapse cut short (as `animated_size` does).
    fn cancel_panel_captures(&mut self, ctx: &mut EventCtx) {
        let cancel = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Cancel,
            position: Point::ZERO,
            button: PointerButton::Primary,
        });
        for pod in std::iter::once(&mut self.panel).chain(self.header.as_mut()) {
            if pod.is_active() {
                pod.event_child(ctx, &cancel);
                pod.set_active(false);
            }
        }
    }

    fn key_event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Only a reachable part is a target: behind a live scrim the content
        // gets no focus-routed input even while a control in it still holds
        // focus. The barrier rises without a press, and a focus-host request
        // yields to a session already inside this widget, so focus cannot be
        // moved off that control when the scrim comes up; it is withheld
        // instead, and reaches it again once the scrim is gone.
        let target = [Part::Header, Part::Panel, Part::Content]
            .into_iter()
            .find(|p| self.reachable(*p).is_some_and(ChildPod::holds_live_focus));
        // A controlled progress means a gesture owns open and close.
        let escape = self.config.open
            && self.config.progress.is_none()
            && self.barrier_live()
            && matches!(event, InputEvent::Key(k) if k.key == Key::Named(NamedKey::Escape));
        // Behind a live scrim Escape is the panel's, unless a control inside
        // the panel holds focus and takes the key itself.
        if escape && !matches!(target, Some(Part::Header | Part::Panel)) {
            self.request_close(ctx);
            return EventResult::Handled;
        }
        let routed = target.map_or(EventResult::Ignored, |p| self.dispatch(p, ctx, event));
        if escape && routed == EventResult::Ignored {
            self.request_close(ctx);
            return EventResult::Handled;
        }
        routed
    }

    fn scrim_press(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        match p.phase {
            PointerPhase::Up => {
                self.scrim_captured = false;
                if self.config.open
                    && self.config.progress.is_none()
                    && !self.panel_rect.contains(p.position)
                {
                    self.request_close(ctx);
                }
            }
            PointerPhase::Cancel => self.scrim_captured = false,
            PointerPhase::Down | PointerPhase::Move => {}
        }
        EventResult::Handled
    }
}

impl Widget for GlyphDockedWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let c = self.config;
        let row_w = sanitize(bc.max().width);
        self.row_w = row_w;
        let narrow = c.mode == GlyphDockMode::Push && row_w - c.width < c.min_content_width;
        self.overlaid = c.mode == GlyphDockMode::Overlay || narrow;
        // A scrim is a barrier, so it needs a way out: no callback, no scrim.
        self.scrim_on = self.on_request_close.is_some()
            && (narrow || (c.mode == GlyphDockMode::Overlay && c.scrim));

        // Unbounded, so a narrower width glides down from the old extent
        // instead of being clamped to the new one.
        let laid = self.extent.layout_child(
            ctx,
            &BoxConstraints::new(Size::ZERO, Size::new(f64::INFINITY, 0.0)),
        );
        let laid_w = sanitize(laid.width);
        self.progress = match (c.progress, c.animate, c.width > 0.0) {
            (Some(p), _, _) => p,
            (None, false, _) => f64::from(u8::from(c.open)),
            (None, true, true) => (laid_w / c.width).clamp(0.0, 1.0),
            (None, true, false) => 0.0,
        };
        let full_w = c.width.min(row_w);
        let extent = if c.animate && c.progress.is_none() {
            // Past the panel's width only while shrinking from a wider shown
            // extent, and an open panel at or past its width never dips
            // below it: a spring's overshoot moves no edge past the panel's.
            let shown = self.panel_rect.width();
            let cap = full_w.max(shown).min(row_w);
            let floor = if c.open && shown >= full_w {
                full_w
            } else {
                0.0
            };
            laid_w.clamp(floor, cap)
        } else {
            self.progress * full_w
        };
        if c.progress.is_some() {
            self.held_extent = extent;
        }

        let content_w = if self.overlaid {
            row_w
        } else {
            (row_w - extent).max(0.0)
        };
        let max_h = bc.max().height;
        let content = self.content.layout_child(
            ctx,
            &if max_h.is_finite() {
                BoxConstraints::tight(Size::new(content_w, max_h))
            } else {
                BoxConstraints::new(
                    Size::new(content_w, bc.min().height),
                    Size::new(content_w, f64::INFINITY),
                )
            },
        );
        let row_h = if max_h.is_finite() {
            max_h
        } else {
            content.height.max(bc.min().height)
        };
        let leading = c.side == GlyphDockSide::Leading;
        let content_x = if leading && !self.overlaid {
            extent
        } else {
            0.0
        };
        self.content.set_origin(Point::new(content_x, 0.0));

        // The surface keeps its full width, pinned to the docking edge; the
        // visible part is the `extent` nearest that edge.
        let (surface_x, visible_x) = if leading {
            (0.0, 0.0)
        } else {
            (row_w - full_w, row_w - extent)
        };
        self.panel_rect = Rect::new(visible_x, 0.0, visible_x + extent, row_h);

        self.header_band = 0.0;
        if let Some(pod) = self.header.as_mut() {
            let inner_w = (full_w - 2.0 * HEADER_PAD_X).max(0.0);
            let size = pod.layout_child(ctx, &BoxConstraints::loose(Size::new(inner_w, row_h)));
            let band = (size.height + 2.0 * HEADER_PAD_Y + HAIRLINE)
                .max(HEADER_MIN_HEIGHT)
                .min(row_h);
            let y = ((band - HAIRLINE - size.height) / 2.0).max(0.0);
            pod.set_origin(Point::new(surface_x + HEADER_PAD_X, y));
            self.header_band = band;
        }
        let body_h = (row_h - self.header_band).max(0.0);
        self.panel
            .layout_child(ctx, &BoxConstraints::tight(Size::new(full_w, body_h)));
        self.panel
            .set_origin(Point::new(surface_x, self.header_band));

        self.size = bc.constrain(Size::new(row_w, row_h));
        self.size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let inks = Inks::resolve(Theme::from_paint_ctx(ctx));
        let modal = self.config.open && self.scrim_on;
        self.appear.paint(ctx, modal);
        // Advances the extent; it requests layout while it moves.
        self.extent.paint_child(ctx, scene);
        self.content.paint_child(ctx, scene);

        let origin = ctx.origin();
        if self.barrier_live() {
            let alpha = SCRIM_ALPHA * self.progress as f32;
            scene.fill_rect(origin, self.size, with_alpha(inks.scrim, alpha));
        }
        if !self.panel_shown() {
            return;
        }
        let r = self.panel_rect + origin.to_vec2();
        let trailing = self.config.side == GlyphDockSide::Trailing;
        if self.overlaid {
            // Cast toward the content, clipped to the row.
            let (cast, blur, color) = inks.shadow;
            let x = if trailing { r.x0 - cast } else { r.x0 + cast };
            scene.push_clip(origin, self.size);
            scene.draw_shadow(Point::new(x, r.y0), r.size(), 0.0, blur, color);
            scene.pop_clip();
        }
        scene.push_clip(r.origin(), r.size());
        scene.fill_rect(r.origin(), r.size(), inks.container);
        if let Some(pod) = self.header.as_mut() {
            let y = r.y0 + self.header_band - HAIRLINE;
            scene.fill_rect(
                Point::new(r.x0, y),
                Size::new(r.width(), HAIRLINE),
                inks.divider,
            );
            pod.paint_child(ctx, scene);
        }
        self.panel.paint_child(ctx, scene);
        // The inner edge: the overlay's border, or Push mode's divider.
        let edge = if self.overlaid {
            Some(inks.border)
        } else {
            self.divider.then_some(inks.divider)
        };
        if let Some(color) = edge {
            let x = if trailing { r.x0 } else { r.x1 - HAIRLINE };
            scene.fill_rect(Point::new(x, r.y0), Size::new(HAIRLINE, r.height()), color);
        }
        scene.pop_clip();
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            frust::authoring::route_event_single(&mut self.extent, ctx, event);
            for part in PARTS {
                if let Some(pod) = self.pod_mut(part) {
                    frust::authoring::route_event_single(pod, ctx, event);
                }
            }
            return EventResult::Ignored;
        }
        if !self.panel_shown() {
            self.cancel_panel_captures(ctx);
        }
        if event.is_focus_routed() {
            return self.key_event(ctx, event);
        }
        if self.scrim_captured {
            return match event {
                InputEvent::Pointer(p) => self.scrim_press(ctx, p),
                _ => EventResult::Handled,
            };
        }
        if let Some(part) = PARTS
            .into_iter()
            .find(|p| self.pod_mut(*p).is_some_and(|pod| pod.is_active()))
        {
            return self.dispatch(part, ctx, event);
        }
        let down = match event {
            InputEvent::Pointer(p) if p.phase == PointerPhase::Down => Some(*p),
            _ => None,
        };
        // A scrimmed panel keeps the focus session across presses, so Escape
        // keeps reaching it (a press that claims nothing would blur it).
        if down.is_some() && self.config.open && self.barrier_live() {
            ctx.request_focus();
        }
        let position = event.position();
        if self.panel_shown() && self.panel_rect.contains(position) {
            let in_header = self.header.as_ref().is_some_and(|h| h.contains(position));
            let part = if in_header { Part::Header } else { Part::Panel };
            let result = self.dispatch(part, ctx, event);
            // An overlaid panel is opaque to the content under it.
            return if self.overlaid {
                EventResult::Handled
            } else {
                result
            };
        }
        if self.barrier_live() {
            if let Some(p) = down
                && presses(&p)
            {
                self.scrim_captured = true;
                ctx.capture_pointer();
            }
            return EventResult::Handled;
        }
        self.dispatch(Part::Content, ctx, event)
    }

    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for part in self.ordered() {
            if let Some(pod) = self.reachable(part) {
                visitor(pod);
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // A live barrier always has a close request to deliver (`layout`).
        if self.barrier_live() && self.config.open {
            // Bounds on the scrim's hit rect, so a Click taps the scrim.
            let (o, r) = (ctx.origin(), self.scrim_rect());
            ctx.push_node(Role::Button, |node| {
                node.set_label(CLOSE_LABEL);
                node.add_action(Action::Click);
                node.set_bounds(frust::accesskit::Rect {
                    x0: o.x + r.x0,
                    y0: o.y + r.y0,
                    x1: o.x + r.x1,
                    y1: o.y + r.y1,
                });
            });
        }
        // Two groups: the content, and the panel region holding the header
        // and the panel body; the region comes first when leading.
        let region_first = self.config.side == GlyphDockSide::Leading;
        for region in [region_first, !region_first] {
            if !region {
                if let Some(pod) = self.reachable(Part::Content) {
                    pod.semantics_child(ctx);
                }
            } else if self.panel_shown() {
                ctx.push_container(
                    Role::Region,
                    |node| {
                        if let Some(label) = &self.label {
                            node.set_label(label.as_str());
                        }
                    },
                    |ctx| {
                        if let Some(pod) = &self.header {
                            pod.semantics_child(ctx);
                        }
                        self.panel.semantics_child(ctx);
                    },
                );
            }
        }
    }

    frust::authoring::visit_children!(extent, content, header, panel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ProbeHits, probe};
    use frust::FrameTime;
    use frust::authoring::{KeyEvent, Modifiers};
    use frust_core::RenderRoot;
    use std::any::Any;
    use std::cell::Cell;

    const ROW: Size = Size::new(1000.0, 600.0);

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

    fn escape() -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    #[derive(Default)]
    struct Dock {
        open: bool,
        closes: u32,
        progress: Option<f64>,
    }

    fn close(s: &mut Dock) {
        s.closes += 1;
        s.open = false;
    }

    /// Records fills and shadows.
    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        shadows: Vec<(Point, Size)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn draw_shadow(&mut self, o: Point, s: Size, _r: f64, _b: f64, _c: Color) {
            self.shadows.push((o, s));
        }
    }

    impl Recorder {
        fn fill_at(&self, rect: Rect) -> Option<Color> {
            self.rects
                .iter()
                .find(|(o, s, _)| Rect::from_origin_size(*o, *s) == rect)
                .map(|r| r.2)
        }
    }

    /// A tappable leaf whose tap count lives in its widget, so it survives
    /// only while the pod does, and which publishes one labelled node.
    struct Tally {
        label: &'static str,
        builds: Rc<Cell<u32>>,
        seen: Rc<Cell<u32>>,
    }

    struct TallyWidget {
        label: &'static str,
        taps: u32,
        pressed: bool,
        seen: Rc<Cell<u32>>,
    }

    impl View<Dock> for Tally {
        type Element = TallyWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> TallyWidget {
            self.builds.set(self.builds.get() + 1);
            TallyWidget {
                label: self.label,
                taps: 0,
                pressed: false,
                seen: self.seen.clone(),
            }
        }
        fn rebuild(&self, _p: &Self, _e: &mut TallyWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    impl Widget for TallyWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            let InputEvent::Pointer(p) = event else {
                return EventResult::Ignored;
            };
            match p.phase {
                PointerPhase::Down => {
                    self.pressed = true;
                    ctx.capture_pointer();
                }
                PointerPhase::Up if self.pressed => {
                    self.pressed = false;
                    self.taps += 1;
                    self.seen.set(self.taps);
                }
                _ => {}
            }
            EventResult::Handled
        }
        fn semantics(&self, ctx: &mut SemanticsCtx) {
            let label = self.label;
            ctx.push_node(Role::Button, |node| node.set_label(label));
        }
    }

    #[derive(Default)]
    struct TallyCells {
        builds: Rc<Cell<u32>>,
        seen: Rc<Cell<u32>>,
    }

    impl TallyCells {
        fn view(&self, label: &'static str) -> Tally {
            Tally {
                label,
                builds: self.builds.clone(),
                seen: self.seen.clone(),
            }
        }
    }

    /// A `RenderRoot` driving one docked view, one 16ms frame at a time.
    struct Rig<F: FnMut(&mut Dock) -> GlyphDockedView<Dock>> {
        root: RenderRoot<Dock, GlyphDockedView<Dock>>,
        state: Dock,
        build: F,
        size: Size,
        ms: f64,
    }

    impl<F: FnMut(&mut Dock) -> GlyphDockedView<Dock>> Rig<F> {
        fn new(size: Size, open: bool, theme: Option<Theme>, build: F) -> Self {
            let mut root = RenderRoot::new();
            if let Some(theme) = theme {
                root.set_theme(Box::new(theme));
            }
            let state = Dock {
                open,
                closes: 0,
                progress: None,
            };
            let mut rig = Rig {
                root,
                state,
                build,
                size,
                ms: 0.0,
            };
            rig.frame();
            rig
        }

        /// Rebuild, lay out, paint; returns the paint.
        fn frame(&mut self) -> Recorder {
            self.root.rebuild(&mut self.build, &mut self.state);
            self.root.layout(self.size);
            let mut rec = Recorder::default();
            self.root.paint(&mut rec, ft_ms(self.ms));
            self.ms += 16.0;
            rec
        }

        /// Run frames until every animation has landed.
        fn settle(&mut self) -> Recorder {
            for _ in 0..180 {
                self.frame();
            }
            self.frame()
        }

        fn widget(&self) -> &GlyphDockedWidget {
            let id = self.root.root_id().expect("root built");
            (self.root.tree().pod(id).expect("root pod").widget() as &dyn Any)
                .downcast_ref::<GlyphDockedWidget>()
                .expect("the root is a GlyphDockedWidget")
        }

        fn content_width(&self) -> f64 {
            self.widget().content.size().width
        }

        fn tap(&mut self, x: f64, y: f64) {
            self.root
                .event(&mut self.state, &ev(PointerPhase::Down, x, y));
            self.root
                .event(&mut self.state, &ev(PointerPhase::Up, x, y));
            self.frame();
        }

        fn region_label(&self) -> Option<String> {
            let update = self.root.semantics();
            update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Region)
                .map(|(_, n)| n.label().unwrap_or_default().to_string())
        }

        fn has_node(&self, label: &str) -> bool {
            let update = self.root.semantics();
            update.nodes.iter().any(|(_, n)| n.label() == Some(label))
        }
    }

    fn reduced_theme() -> Theme {
        let mut theme = crate::baseline();
        theme.motion.reduce_motion = true;
        theme
    }

    fn focus_count(w: &GlyphDockedWidget) -> usize {
        let mut n = 0;
        w.visit_focus_children(&mut |_| n += 1);
        n
    }

    fn controlled(mode: GlyphDockMode) -> impl FnMut(&mut Dock) -> GlyphDockedView<Dock> {
        move |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None))
                .open(s.open)
                .mode(mode)
                .scrim(true)
                .on_request_close(close)
                .progress(s.progress)
        }
    }

    #[test]
    fn a_controlled_progress_lays_the_panel_at_that_fraction_in_both_modes() {
        for mode in [GlyphDockMode::Push, GlyphDockMode::Overlay] {
            let mut rig = Rig::new(ROW, false, None, controlled(mode));
            rig.state.progress = Some(0.5);
            rig.frame();
            rig.frame();
            let w = rig.widget();
            assert_eq!(
                w.panel_rect,
                Rect::new(840.0, 0.0, 1000.0, 600.0),
                "{mode:?}"
            );
            assert_eq!(w.progress, 0.5);
            if mode == GlyphDockMode::Push {
                assert_eq!(rig.content_width(), 840.0);
            } else {
                assert_eq!(rig.content_width(), ROW.width);
                let rec = rig.frame();
                assert_eq!(
                    rec.fill_at(Rect::from_origin_size(Point::ZERO, ROW)),
                    Some(with_alpha(SCRIM, SCRIM_ALPHA * 0.5)),
                    "half alpha"
                );
            }
        }
    }

    #[test]
    fn the_barrier_follows_the_controlled_progress() {
        let mut rig = Rig::new(ROW, false, None, controlled(GlyphDockMode::Overlay));
        rig.state.progress = Some(0.0);
        rig.frame();
        rig.frame();
        assert!(!rig.widget().barrier_live(), "off at 0.0");
        rig.state.progress = Some(0.3);
        rig.frame();
        rig.frame();
        assert!(rig.widget().barrier_live(), "on above the epsilon");
    }

    #[test]
    fn clearing_the_progress_settles_without_a_jump() {
        for (open, end) in [(true, 320.0), (false, 0.0)] {
            let mut rig = Rig::new(ROW, false, None, controlled(GlyphDockMode::Overlay));
            rig.state.progress = Some(0.5);
            rig.frame();
            rig.frame();
            let held = rig.widget().panel_rect.width();
            assert_eq!(held, 160.0);
            rig.state.progress = None;
            rig.state.open = open;
            rig.frame();
            assert_eq!(
                rig.widget().panel_rect.width(),
                held,
                "the first frame after clearing shows the last extent"
            );
            rig.settle();
            assert_eq!(rig.widget().panel_rect.width(), end);
        }
    }

    #[test]
    fn clearing_the_progress_on_a_narrow_row_does_not_jump() {
        const NARROW: Size = Size::new(300.0, 600.0);
        for mode in [GlyphDockMode::Push, GlyphDockMode::Overlay] {
            for open in [true, false] {
                let mut rig = Rig::new(NARROW, false, None, controlled(mode));
                rig.state.progress = Some(0.5);
                rig.frame();
                rig.frame();
                let held = rig.widget().panel_rect.width();
                assert_eq!(held, 150.0, "{mode:?}");
                rig.state.progress = None;
                rig.state.open = open;
                rig.frame();
                assert_eq!(
                    rig.widget().panel_rect.width(),
                    held,
                    "{mode:?} open({open}): first frame after clearing"
                );
            }
        }
    }

    #[test]
    fn clearing_the_progress_after_a_row_only_change_does_not_jump() {
        const WIDE: Size = Size::new(300.0, 600.0);
        const NARROWER: Size = Size::new(200.0, 600.0);
        for open in [true, false] {
            let mut rig = Rig::new(WIDE, false, None, controlled(GlyphDockMode::Overlay));
            rig.state.progress = Some(0.5);
            rig.frame();
            rig.frame();
            assert_eq!(rig.widget().panel_rect.width(), 150.0);
            rig.size = NARROWER;
            rig.frame();
            let held = rig.widget().panel_rect.width();
            assert_eq!(held, 100.0, "half of the new full width");
            rig.state.progress = None;
            rig.state.open = open;
            rig.frame();
            assert_eq!(
                rig.widget().panel_rect.width(),
                held,
                "open({open}): first frame after clearing"
            );
        }
    }

    #[test]
    fn a_scrim_press_and_escape_do_not_close_while_progress_is_set() {
        let mut rig = Rig::new(ROW, true, None, controlled(GlyphDockMode::Overlay));
        rig.state.progress = Some(0.6);
        rig.frame();
        rig.frame();
        assert!(rig.widget().barrier_live());
        rig.tap(100.0, 300.0);
        rig.root.event(&mut rig.state, &escape());
        rig.frame();
        assert_eq!(rig.state.closes, 0, "the gesture owns open and close");
        rig.state.progress = None;
        rig.settle();
        rig.tap(100.0, 300.0);
        assert_eq!(rig.state.closes, 1, "the scrim tap closes again");
        rig.state.open = true;
        rig.settle();
        rig.root.event(&mut rig.state, &escape());
        assert_eq!(rig.state.closes, 2, "Escape closes again");
    }

    #[test]
    fn a_non_finite_progress_behaves_as_none() {
        let mut rig = Rig::new(ROW, true, None, controlled(GlyphDockMode::Push));
        rig.state.progress = Some(f64::NAN);
        rig.settle();
        assert_eq!(rig.widget().panel_rect.width(), 320.0, "open decides");
        rig.state.progress = Some(7.0);
        rig.settle();
        assert_eq!(rig.widget().panel_rect.width(), 320.0, "clamped to 1.0");
    }

    #[test]
    fn push_open_gives_the_content_the_row_minus_the_panel() {
        let rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None)).open(s.open)
        });
        let w = rig.widget();
        assert_eq!(rig.content_width(), ROW.width - GLYPH_DOCKED_PANEL_WIDTH);
        assert_eq!(w.panel_rect, Rect::new(680.0, 0.0, 1000.0, 600.0));
        assert_eq!(
            w.panel.size(),
            Size::new(320.0, 600.0),
            "laid at full width"
        );
        assert!(!w.overlaid && !w.scrim_on);
    }

    #[test]
    fn a_closed_panel_gives_the_content_the_row_and_takes_no_taps_or_semantics() {
        let (content, panel) = (TallyCells::default(), TallyCells::default());
        let mut rig = Rig::new(ROW, false, None, |s: &mut Dock| {
            glyph_docked(content.view("content"), panel.view("in-panel"))
                .open(s.open)
                .semantics_label("Inspector")
        });
        assert_eq!(rig.content_width(), ROW.width);
        assert!(!rig.widget().panel_shown());
        assert_eq!(
            focus_count(rig.widget()),
            1,
            "only the content is traversable"
        );
        rig.tap(900.0, 300.0);
        assert_eq!(content.seen.get(), 1, "the content covers the panel's edge");
        assert_eq!(panel.seen.get(), 0, "the closed panel takes no taps");
        assert_eq!(rig.region_label(), None, "no region while closed");
        assert!(!rig.has_node("in-panel"), "nor the panel's own nodes");
        assert!(rig.has_node("content"));
    }

    #[test]
    fn toggling_keeps_both_children_mounted_with_their_state() {
        let (content, panel) = (TallyCells::default(), TallyCells::default());
        let mut rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(content.view("content"), panel.view("in-panel")).open(s.open)
        });
        rig.tap(100.0, 300.0);
        rig.tap(900.0, 300.0);
        assert_eq!((content.seen.get(), panel.seen.get()), (1, 1));

        rig.state.open = false;
        rig.settle();
        rig.tap(100.0, 300.0);
        rig.state.open = true;
        rig.settle();
        rig.tap(900.0, 300.0);
        assert_eq!(content.seen.get(), 2, "the content's own count carried on");
        assert_eq!(panel.seen.get(), 2, "and the panel's");
        assert_eq!(
            (content.builds.get(), panel.builds.get()),
            (1, 1),
            "never rebuilt"
        );
    }

    #[test]
    fn opening_and_closing_pass_through_intermediate_widths_and_land() {
        let mut rig = Rig::new(ROW, false, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None)).open(s.open)
        });
        for (open, end) in [(true, 680.0), (false, 1000.0)] {
            rig.state.open = open;
            let mut widths = Vec::new();
            for _ in 0..120 {
                rig.frame();
                widths.push(rig.content_width());
            }
            assert!(
                widths.iter().any(|w| *w > 680.0 && *w < 1000.0),
                "an intermediate width: {widths:?}"
            );
            rig.frame();
            assert_eq!(rig.content_width(), end, "landed exactly");
        }
        assert!(!rig.widget().panel_shown(), "closed again");
    }

    #[test]
    fn reduce_motion_snaps_in_one_paint() {
        let mut rig = Rig::new(ROW, false, Some(reduced_theme()), |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None)).open(s.open)
        });
        rig.state.open = true;
        rig.frame();
        assert_eq!(rig.content_width(), 1000.0, "the retarget paints first");
        rig.frame();
        assert_eq!(
            rig.content_width(),
            680.0,
            "then the snapped extent lays out"
        );
    }

    #[test]
    fn animate_false_snaps_on_the_rebuild() {
        let mut rig = Rig::new(ROW, false, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None))
                .open(s.open)
                .animate(false)
        });
        rig.state.open = true;
        rig.frame();
        assert_eq!(rig.content_width(), 680.0);
    }

    #[test]
    fn overlay_keeps_the_content_full_width_and_paints_over_its_edge() {
        let (content, panel) = (Rc::new(ProbeHits::default()), Rc::new(ProbeHits::default()));
        let mut rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(probe(10.0, 10.0, &content), probe(10.0, 10.0, &panel))
                .open(s.open)
                .mode(GlyphDockMode::Overlay)
                .on_request_close(close)
        });
        let rec = rig.frame();
        assert_eq!(rig.content_width(), ROW.width);
        let w = rig.widget();
        assert!(w.overlaid && !w.scrim_on, "no scrim by default");
        assert_eq!(rec.fill_at(w.panel_rect), Some(CONTAINER), "the surface");
        assert_eq!(
            rec.fill_at(Rect::new(680.0, 0.0, 681.0, 600.0)),
            Some(BORDER),
            "the inner-side border"
        );
        assert_eq!(rec.shadows.len(), 1, "a soft shadow");
        assert!(rec.shadows[0].0.x < 680.0, "cast toward the content");
        assert!(
            rec.rects.iter().all(|r| r.1 != ROW),
            "no scrim fill: {:?}",
            rec.rects
        );

        rig.tap(100.0, 300.0);
        assert_eq!(
            content.taps.get(),
            1,
            "the content outside the panel is live"
        );
        rig.tap(900.0, 300.0);
        assert_eq!(panel.taps.get(), 1, "the panel takes its own taps");
        assert_eq!(content.downs.get(), 1, "the panel is opaque to the content");
        assert_eq!(rig.state.closes, 0);
    }

    #[test]
    fn an_overlay_scrim_tap_requests_close_and_swallows_the_tap() {
        let content = Rc::new(ProbeHits::default());
        let mut rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(probe(10.0, 10.0, &content), SizedBox(None, None))
                .open(s.open)
                .mode(GlyphDockMode::Overlay)
                .scrim(true)
                .on_request_close(close)
        });
        let rec = rig.frame();
        assert_eq!(
            rec.fill_at(Rect::from_origin_size(Point::ZERO, ROW)),
            Some(with_alpha(SCRIM, SCRIM_ALPHA)),
            "the scrim dims the row"
        );
        rig.tap(100.0, 300.0);
        assert_eq!(rig.state.closes, 1);
        assert!(!rig.state.open);
        assert_eq!(content.downs.get(), 0, "the scrim swallowed the press");
    }

    #[test]
    fn escape_behind_a_scrim_requests_close() {
        let mut rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None))
                .open(s.open)
                .mode(GlyphDockMode::Overlay)
                .scrim(true)
                .on_request_close(close)
        });
        // The frame the panel's focus-on-appear request asked for.
        rig.frame();
        assert!(rig.root.is_focus_active(), "the panel took the session");
        rig.root.event(&mut rig.state, &escape());
        assert_eq!(rig.state.closes, 1);
    }

    #[test]
    fn non_modal_modes_leave_escape_alone() {
        for mode in [GlyphDockMode::Push, GlyphDockMode::Overlay] {
            let view = glyph_docked::<Dock>(SizedBox(None, None), SizedBox(None, None))
                .mode(mode)
                .on_request_close(close);
            let mut counter = 0u64;
            let mut w = View::<Dock>::build(&view, &mut BuildCtx::new(&mut counter));
            w.layout(&mut LayoutCtx::new(), &BoxConstraints::tight(ROW));
            let mut state = Dock::default();
            {
                let state_any: &mut dyn Any = &mut state;
                let mut ctx = EventCtx::new(state_any, Point::ZERO, ROW);
                assert_eq!(w.event(&mut ctx, &escape()), EventResult::Ignored);
            }
            assert_eq!(state.closes, 0, "{mode:?} is non-modal");
        }
    }

    #[test]
    fn a_narrow_push_row_falls_back_to_an_overlay_with_a_scrim() {
        let content = Rc::new(ProbeHits::default());
        let mut rig = Rig::new(Size::new(500.0, 600.0), true, None, |s: &mut Dock| {
            glyph_docked(probe(10.0, 10.0, &content), SizedBox(None, None))
                .open(s.open)
                .on_request_close(close)
        });
        let w = rig.widget();
        assert!(w.overlaid && w.scrim_on, "500 - 320 leaves less than 320");
        assert_eq!(rig.content_width(), 500.0, "the content keeps the row");
        assert_eq!(w.panel_rect.x0, 180.0);
        rig.tap(50.0, 300.0);
        assert_eq!(rig.state.closes, 1, "the fallback's scrim requests close");
        assert_eq!(content.downs.get(), 0);
    }

    #[test]
    fn a_leading_panel_docks_left_and_pushes_the_content_right() {
        let rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None))
                .open(s.open)
                .side(GlyphDockSide::Leading)
        });
        let w = rig.widget();
        assert_eq!(w.panel_rect, Rect::new(0.0, 0.0, 320.0, 600.0));
        assert_eq!(w.content.origin(), Point::new(320.0, 0.0));
        assert_eq!(rig.content_width(), 680.0);
    }

    #[test]
    fn a_header_is_a_fixed_row_above_the_panel_body() {
        let (header, body) = (Rc::new(ProbeHits::default()), Rc::new(ProbeHits::default()));
        let mut rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), probe(10.0, 10.0, &body))
                .open(s.open)
                .header(probe(100.0, 24.0, &header))
        });
        let rec = rig.frame();
        let w = rig.widget();
        let band = 24.0 + 2.0 * HEADER_PAD_Y + HAIRLINE;
        assert_eq!(w.header_band, band);
        let h = w.header.as_ref().expect("header pod");
        assert_eq!(h.origin(), Point::new(680.0 + HEADER_PAD_X, HEADER_PAD_Y));
        assert_eq!(w.panel.origin(), Point::new(680.0, band));
        assert_eq!(w.panel.size(), Size::new(320.0, 600.0 - band));
        assert_eq!(
            rec.fill_at(Rect::new(680.0, band - HAIRLINE, 1000.0, band)),
            Some(DIVIDER),
            "the header's bottom hairline"
        );
        rig.tap(700.0, 20.0);
        rig.tap(700.0, 300.0);
        assert_eq!((header.taps.get(), body.taps.get()), (1, 1));
    }

    #[test]
    fn wider_panels_take_their_width_from_the_row() {
        for width in [360.0, 400.0] {
            let rig = Rig::new(ROW, true, None, move |s: &mut Dock| {
                glyph_docked(SizedBox(None, None), SizedBox(None, None))
                    .open(s.open)
                    .width(width)
            });
            assert_eq!(rig.content_width(), ROW.width - width);
            assert_eq!(rig.widget().panel.size().width, width);
        }
    }

    #[test]
    fn a_panel_wider_than_the_row_is_capped_to_it() {
        let rig = Rig::new(Size::new(375.0, 600.0), true, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None))
                .open(s.open)
                .width(400.0)
        });
        let w = rig.widget();
        assert_eq!(w.panel_rect, Rect::new(0.0, 0.0, 375.0, 600.0));
        assert_eq!(w.panel.size().width, 375.0, "laid at the capped width");
    }

    #[test]
    fn semantics_publish_a_labelled_region_and_a_scrim_button() {
        let panel = TallyCells::default();
        let mut rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), panel.view("in-panel"))
                .open(s.open)
                .mode(GlyphDockMode::Overlay)
                .scrim(true)
                .on_request_close(close)
                .semantics_label("Inspector")
        });
        assert_eq!(rig.region_label().as_deref(), Some("Inspector"));
        assert!(
            rig.has_node("in-panel"),
            "the panel's nodes sit in the region"
        );
        let update = rig.root.semantics();
        let (id, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(CLOSE_LABEL))
            .map(|(id, n)| (*id, n.clone()))
            .expect("the scrim's close button");
        assert!(node.supports_action(Action::Click));
        let b = node.bounds().expect("bounds");
        assert_eq!(
            (b.x0, b.y0, b.x1, b.y1),
            (0.0, 0.0, 680.0, 600.0),
            "the scrim's hit rect"
        );
        rig.root
            .perform_accessibility_action(&mut rig.state, id, Action::Click);
        assert_eq!(rig.state.closes, 1, "an accessibility Click closes once");
    }

    #[test]
    fn a_non_baseline_theme_recolours_the_panel() {
        let paint = |theme: Option<Theme>| {
            let mut rig = Rig::new(ROW, true, theme, |s: &mut Dock| {
                glyph_docked(SizedBox(None, None), SizedBox(None, None)).open(s.open)
            });
            let rec = rig.frame();
            let rect = rig.widget().panel_rect;
            (
                rec.fill_at(rect),
                rec.fill_at(Rect::new(680.0, 0.0, 681.0, 600.0)),
            )
        };
        let light = crate::baseline().with_brightness(frust::Brightness::Light);
        let (surface, divider) = paint(Some(light.clone()));
        assert_eq!(surface, Some(light.scheme().surface_container_high));
        assert_eq!(
            divider,
            Some(light.scheme().outline_variant),
            "Push's divider"
        );
        let dark = crate::baseline();
        assert_ne!(
            paint(Some(dark)).0,
            surface,
            "the surface follows the theme"
        );
        assert_eq!(
            paint(None),
            (Some(CONTAINER), Some(DIVIDER)),
            "unthemed fallbacks"
        );
    }

    #[test]
    fn divider_false_drops_the_push_hairline() {
        let mut rig = Rig::new(ROW, true, None, |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None))
                .open(s.open)
                .divider(false)
        });
        let rec = rig.frame();
        assert_eq!(rec.fill_at(Rect::new(680.0, 0.0, 681.0, 600.0)), None);
    }

    #[test]
    fn without_a_close_callback_no_scrim_locks_the_content() {
        // The narrow Push fallback and an explicit Overlay scrim alike.
        let narrow = Size::new(375.0, 600.0);
        let cases: [(Size, GlyphDockMode, bool); 2] = [
            (narrow, GlyphDockMode::Push, false),
            (ROW, GlyphDockMode::Overlay, true),
        ];
        for (size, mode, scrim) in cases {
            for with_close in [false, true] {
                let (content, panel) = (TallyCells::default(), TallyCells::default());
                let mut rig = Rig::new(size, true, None, |s: &mut Dock| {
                    let view = glyph_docked(content.view("content"), panel.view("in-panel"))
                        .open(s.open)
                        .mode(mode)
                        .scrim(scrim);
                    if with_close {
                        view.on_request_close(close)
                    } else {
                        view
                    }
                });
                let rec = rig.settle();
                let w = rig.widget();
                assert!(w.overlaid, "{mode:?}: the panel lies over the content");
                assert_eq!(w.scrim_on, with_close, "{mode:?}: a scrim needs a way out");
                let scrim_fill = rec
                    .rects
                    .iter()
                    .any(|r| r.0 == Point::ZERO && r.1 == size && r.2 != CONTAINER);
                assert_eq!(scrim_fill, with_close, "{mode:?}: the scrim paints");
                if with_close {
                    // As before: the content is behind a barrier.
                    assert_eq!(focus_count(w), 1, "{mode:?}: only the panel");
                    assert!(!rig.has_node("content"));
                    rig.tap(20.0, 300.0);
                    assert_eq!(content.seen.get(), 0, "{mode:?}: the scrim took it");
                    assert_eq!(rig.state.closes, 1);
                    continue;
                }
                assert_eq!(focus_count(w), 2, "{mode:?}: content and panel");
                assert!(rig.has_node("content"), "{mode:?}: content in semantics");
                assert!(rig.has_node("in-panel"));
                assert!(!rig.has_node(CLOSE_LABEL), "{mode:?}: no scrim button");
                rig.tap(20.0, 300.0);
                assert_eq!(content.seen.get(), 1, "{mode:?}: the content is live");
                rig.tap(size.width - 20.0, 300.0);
                assert_eq!(panel.seen.get(), 1, "{mode:?}: the panel too");
                assert_eq!(content.seen.get(), 1, "{mode:?}: over the content");
                rig.root.event(&mut rig.state, &escape());
                assert!(rig.state.open, "{mode:?}: Escape does nothing");
                assert_eq!(rig.state.closes, 0);
            }
        }
    }

    /// What a [`KeyLeaf`] received while it held focus.
    #[derive(Default)]
    struct KeyHits {
        enters: Cell<u32>,
        text: std::cell::RefCell<String>,
    }

    /// A full-size focusable leaf that takes focus on a press, counts Enter
    /// (a button's activation) and collects committed text (a field's typing).
    struct KeyLeaf(Rc<KeyHits>);

    struct KeyLeafWidget(Rc<KeyHits>);

    impl View<Dock> for KeyLeaf {
        type Element = KeyLeafWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> KeyLeafWidget {
            KeyLeafWidget(self.0.clone())
        }
        fn rebuild(&self, _p: &Self, _e: &mut KeyLeafWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
    }

    impl Widget for KeyLeafWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.max()
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
        fn is_focusable(&self) -> bool {
            true
        }
        fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
            match event {
                InputEvent::Pointer(p) if p.phase == PointerPhase::Down => {
                    ctx.request_focus();
                    EventResult::Handled
                }
                InputEvent::Key(k) if k.key == Key::Named(NamedKey::Enter) => {
                    self.0.enters.set(self.0.enters.get() + 1);
                    EventResult::Handled
                }
                InputEvent::Ime(frust_core::ImeEvent::Commit(t)) => {
                    self.0.text.borrow_mut().push_str(t);
                    EventResult::Handled
                }
                _ => EventResult::Ignored,
            }
        }
    }

    fn enter() -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    fn typed(text: &str) -> InputEvent {
        InputEvent::Ime(frust_core::ImeEvent::Commit(text.into()))
    }

    #[test]
    fn a_live_scrim_withholds_keys_and_text_from_a_focused_content_control() {
        let hits = Rc::new(KeyHits::default());
        let mut rig = Rig::new(ROW, false, None, |s: &mut Dock| {
            glyph_docked(KeyLeaf(hits.clone()), SizedBox(None, None))
                .open(s.open)
                .mode(GlyphDockMode::Overlay)
                .scrim(true)
                .on_request_close(close)
        });
        rig.tap(100.0, 300.0);
        assert!(rig.root.is_focus_active(), "the content control took focus");
        rig.root.event(&mut rig.state, &enter());
        rig.root.event(&mut rig.state, &typed("a"));
        assert_eq!(hits.enters.get(), 1, "keys reach it while closed");
        assert_eq!(*hits.text.borrow(), "a");

        // Opened from the content (its own button, say): it keeps focus.
        rig.state.open = true;
        rig.settle();
        assert!(rig.widget().barrier_live());
        rig.root.event(&mut rig.state, &enter());
        rig.root.event(&mut rig.state, &typed("b"));
        assert_eq!(
            hits.enters.get(),
            1,
            "Enter does not fire it behind the scrim"
        );
        assert_eq!(*hits.text.borrow(), "a", "nor does typing reach it");

        rig.root.event(&mut rig.state, &escape());
        assert_eq!(rig.state.closes, 1, "Escape still asks to close");
        rig.settle();
        assert!(!rig.widget().barrier_live());
        rig.root.event(&mut rig.state, &enter());
        rig.root.event(&mut rig.state, &typed("c"));
        assert_eq!(hits.enters.get(), 2, "keys reach it again once closed");
        assert_eq!(*hits.text.borrow(), "ac");
    }

    #[test]
    fn a_narrower_width_glides_down_like_a_wider_one_glides_up() {
        let width = Rc::new(Cell::new(400.0));
        let w = width.clone();
        let mut rig = Rig::new(ROW, true, None, move |s: &mut Dock| {
            glyph_docked(SizedBox(None, None), SizedBox(None, None))
                .open(s.open)
                .width(w.get())
        });
        rig.settle();
        assert_eq!(rig.content_width(), 600.0);
        for (to, start, end) in [(320.0, 600.0, 680.0), (400.0, 680.0, 600.0)] {
            width.set(to);
            let mut widths = Vec::new();
            for _ in 0..120 {
                rig.frame();
                widths.push(rig.content_width());
            }
            assert_eq!(widths[0], start, "the retarget starts from the old extent");
            assert!(
                widths.iter().any(|w| *w > 600.0 && *w < 680.0),
                "an intermediate width going to {to}: {widths:?}"
            );
            assert!(
                widths.iter().all(|w| (600.0..=680.0).contains(w)),
                "never past either end: {widths:?}"
            );
            rig.frame();
            assert_eq!(rig.content_width(), end, "landed exactly at {to}");
            assert_eq!(rig.widget().panel_rect.width(), to);
        }
    }
}
