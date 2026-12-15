//! A disclosure: one header that shows or hides its content below it.
//!
//! The part owns its open flag by default, so a screen can hold several
//! independent "details" lines without state of its own; an app that needs to
//! drive the flag passes it in and the part becomes controlled.
//!
//! - **Uncontrolled** (the default): the flag lives in the retained widget, so it
//!   survives every rebuild of the parent. It starts closed, or at
//!   [`DisclosureView::default_open`]. A press flips it and reports the new value
//!   through [`DisclosureView::on_toggle`].
//! - **Controlled**: [`DisclosureView::open`] pins the shown value. A press only
//!   reports the requested value; the part changes when the app passes it back.
//!
//! The reveal is [`bouncy_accordion`](super::bouncy_accordion)'s construction on
//! a short ease instead of a spring: the content is laid out at its natural
//! height, the part reports `header + reveal · content` and clips the content to
//! that band, and `paint` asks for layout while the reveal moves. Reduce motion
//! snaps it. The header is the Tab stop and the toggle target (Enter, Space or a
//! press anywhere on it); the content joins traversal, routing and semantics
//! only while the part is open.

use std::rc::Rc;
use std::time::Duration;

use frust::FrameTime;
use frust::Theme;
use frust::accesskit::Rect as AccessRect;
use frust::authoring::{
    Action, Affine, AnyView, BezPath, BoxConstraints, Brush, BuildCtx, ChangeFlags, ChildPod,
    Color, ErasedArgCallback, EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx, PaintScene,
    Point, PointerPhase, Role, SemanticsAction, SemanticsCtx, Size, View, Widget, any, build_child,
    erase_callback_arg, event_child_reporting_claim, rebuild_child, route_event_single,
    teardown_child,
    text::{FontWeight, TextStyle},
};

use crate::motion::Ramp;
use crate::press::{draw_focus_ring, is_activation_key, presses};
use crate::style::{ACTIVE_CURSOR, DISABLED_OPACITY, disabled_tint, resolve_radius};
use crate::text::{LabelRun, ThemeTextType, label_style, themed_style};
use crate::tokens::motion::EASE_OUT;
use crate::tokens::{BeuiMetrics, BeuiTokens, color_scheme_light};

/// The reveal's ramp: a short ease with no overshoot.
pub const DISCLOSURE_REVEAL: Ramp = Ramp::eased(Duration::from_millis(180), EASE_OUT);

/// Gap between the focus ring and the header's edge.
const RING_OFFSET: f64 = 2.0;
/// Stroke width of the chevron.
const CHEVRON_STROKE: f64 = 1.5;

/// The chrome a [`disclosure`] paints around its header and content.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisclosureVariant {
    /// No surface: the title with the chevron right after it, the content
    /// flush with the title's leading edge.
    #[default]
    Plain,
    /// A `surface_container` panel with `radius_list` corners and
    /// `padding_x_input` side padding; the chevron sits at the trailing edge.
    Card,
}

/// A view-held toggle callback, erased on build.
type OnToggle<State> = Rc<dyn Fn(&mut State, bool)>;

/// A declarative beUI disclosure. See the [module docs](self).
pub struct DisclosureView<State: 'static> {
    title: String,
    content: AnyView<State>,
    variant: DisclosureVariant,
    default_open: bool,
    open: Option<bool>,
    disabled: bool,
    on_toggle: Option<OnToggle<State>>,
}

/// Create a disclosure headed by `title` that shows or hides `content`; it is
/// closed and keeps its own open flag until a builder says otherwise.
///
/// ```
/// use frust_beui::components::disclosure::{DisclosureVariant, disclosure};
///
/// let details = disclosure::<Vec<bool>, _>("Technical details", frust::text("Build 42"))
///     .variant(DisclosureVariant::Card)
///     .on_toggle(|log: &mut Vec<bool>, open| log.push(open));
/// # let _ = details;
/// ```
pub fn disclosure<State: 'static, V: View<State>>(
    title: impl Into<String>,
    content: V,
) -> DisclosureView<State> {
    DisclosureView {
        title: title.into(),
        content: any(content),
        variant: DisclosureVariant::Plain,
        default_open: false,
        open: None,
        disabled: false,
        on_toggle: None,
    }
}

impl<State: 'static> DisclosureView<State> {
    /// The open flag an uncontrolled part starts with (default `false`). Read
    /// once, when the part is first built.
    ///
    /// ```
    /// # use frust_beui::components::disclosure::disclosure;
    /// let shown = disclosure::<(), _>("Details", frust::text("Body")).default_open(true);
    /// # let _ = shown;
    /// ```
    #[must_use]
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Make the part controlled: it shows exactly `open` and never flips
    /// itself; a press reports the requested value through
    /// [`on_toggle`](Self::on_toggle).
    ///
    /// ```
    /// # use frust_beui::components::disclosure::disclosure;
    /// let pinned = disclosure::<bool, _>("Details", frust::text("Body"))
    ///     .open(false)
    ///     .on_toggle(|open: &mut bool, requested| *open = requested);
    /// # let _ = pinned;
    /// ```
    #[must_use]
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Report every requested change, in both modes, with the value asked for.
    ///
    /// ```
    /// # use frust_beui::components::disclosure::disclosure;
    /// let logged = disclosure::<Vec<bool>, _>("Details", frust::text("Body"))
    ///     .on_toggle(|log: &mut Vec<bool>, open| log.push(open));
    /// # let _ = logged;
    /// ```
    #[must_use]
    pub fn on_toggle(mut self, on_toggle: impl Fn(&mut State, bool) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(on_toggle));
        self
    }

    /// Pick the chrome (default [`DisclosureVariant::Plain`]).
    ///
    /// ```
    /// # use frust_beui::components::disclosure::{DisclosureVariant, disclosure};
    /// let panel = disclosure::<(), _>("Details", frust::text("Body"))
    ///     .variant(DisclosureVariant::Card);
    /// # let _ = panel;
    /// ```
    #[must_use]
    pub fn variant(mut self, variant: DisclosureVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Make the header inert: dimmed, no Tab stop, no toggle.
    ///
    /// ```
    /// # use frust_beui::components::disclosure::disclosure;
    /// let inert = disclosure::<(), _>("Details", frust::text("Body")).disabled(true);
    /// # let _ = inert;
    /// ```
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The reveal: where it is, where it is going, and when the flight started.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reveal {
    value: f64,
    from: Option<f64>,
    target: f64,
    started: Option<FrameTime>,
}

impl Reveal {
    fn at_rest(open: bool) -> Self {
        let value = if open { 1.0 } else { 0.0 };
        Reveal {
            value,
            from: None,
            target: value,
            started: None,
        }
    }

    /// Retarget toward `open`, leaving from wherever the reveal is displaying.
    fn retarget(&mut self, open: bool) {
        let target = if open { 1.0 } else { 0.0 };
        if self.target == target {
            return;
        }
        self.from = Some(self.value);
        self.target = target;
        self.started = None;
    }

    /// Step to `now`, returning whether the reveal is still moving.
    fn advance(&mut self, now: FrameTime, reduce_motion: bool) -> bool {
        let Some(from) = self.from.filter(|_| !reduce_motion) else {
            self.from = None;
            self.started = None;
            self.value = self.target;
            return false;
        };
        let started = *self.started.get_or_insert(now);
        let elapsed = now.saturating_sub(started);
        if DISCLOSURE_REVEAL.is_settled(elapsed) {
            self.from = None;
            self.started = None;
            self.value = self.target;
            return false;
        }
        let t = DISCLOSURE_REVEAL.progress(elapsed);
        self.value = (from + (self.target - from) * t).clamp(0.0, 1.0);
        true
    }
}

impl<State: 'static> View<State> for DisclosureView<State> {
    type Element = DisclosureWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> DisclosureWidget {
        let open = self.open.unwrap_or(self.default_open);
        DisclosureWidget {
            title: LabelRun::new(self.title.clone()),
            content: build_child(&self.content, ctx),
            variant: self.variant,
            disabled: self.disabled,
            controlled: self.open.is_some(),
            open,
            reveal: Reveal::at_rest(open),
            content_height: 0.0,
            header_height: 0.0,
            pad_x: 0.0,
            hovered: false,
            captured: false,
            on_toggle: self.on_toggle.as_ref().map(erase_callback_arg),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut DisclosureWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        element.on_toggle = self.on_toggle.as_ref().map(erase_callback_arg);
        if element.title.set_content(self.title.clone()) || element.variant != self.variant {
            element.variant = self.variant;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if element.disabled != self.disabled {
            element.disabled = self.disabled;
            element.captured = false;
            element.hovered = false;
            flags |= ChangeFlags::PAINT;
        }
        element.controlled = self.open.is_some();
        if let Some(open) = self.open
            && open != element.open
        {
            element.set_open(open);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags | rebuild_child(&prev.content, &self.content, &mut element.content, ctx)
    }

    fn teardown(&self, element: &mut DisclosureWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.content, &mut element.content, ctx);
    }
}

/// The retained widget for a [`DisclosureView`]; it holds the open flag of an
/// uncontrolled part.
pub struct DisclosureWidget {
    title: LabelRun,
    content: ChildPod,
    variant: DisclosureVariant,
    disabled: bool,
    controlled: bool,
    /// The shown value: the widget's own in uncontrolled mode, the app's in
    /// controlled mode.
    open: bool,
    reveal: Reveal,
    /// The content's natural height plus its bottom inset, measured every layout.
    content_height: f64,
    header_height: f64,
    pad_x: f64,
    /// The latched header hover, self-corrected from `PaintCtx::is_hovered`.
    hovered: bool,
    /// Whether a header `Down` armed a press.
    captured: bool,
    on_toggle: Option<ErasedArgCallback<bool>>,
}

impl DisclosureWidget {
    /// Whether the content is shown (the target of the reveal, not its progress).
    pub fn is_open(&self) -> bool {
        self.open
    }

    fn set_open(&mut self, open: bool) {
        if self.open != open {
            // The header's expanded flag and the published content change with
            // no rebuild of the uncontrolled part: ask the shells to republish.
            frust::request_semantics_refresh();
        }
        self.open = open;
        self.reveal.retarget(open);
    }

    /// The revealed band's height.
    fn band_height(&self) -> f64 {
        (self.reveal.value * self.content_height).max(0.0)
    }

    /// Whether widget-local `pos` lies on the header.
    fn on_header(&self, pos: Point, width: f64) -> bool {
        pos.x >= 0.0 && pos.x < width && pos.y >= 0.0 && pos.y < self.header_height
    }

    /// Ask for the other value: flip it when uncontrolled, then report it.
    fn request_toggle(&mut self, ctx: &mut EventCtx) {
        if self.disabled {
            return;
        }
        let requested = !self.open;
        if !self.controlled {
            self.set_open(requested);
            ctx.request_layout();
        }
        ctx.request_redraw();
        if let Some(on_toggle) = &mut self.on_toggle {
            on_toggle(ctx, requested);
        }
    }

    /// Answer an action aimed at the header node: slot 0 is the widget's own.
    fn answer_semantics(&mut self, ctx: &mut EventCtx, action: &SemanticsAction) -> EventResult {
        if ctx.semantics_slot() != Some(0) || action.action != Action::Click || self.disabled {
            return EventResult::Ignored;
        }
        self.request_toggle(ctx);
        EventResult::Handled
    }

    /// The content's routing for a pointer event, ahead of the header's own.
    fn route_content(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> Option<EventResult> {
        self.content.retire_stale_focus_link();
        if self.content.is_active() {
            return Some(route_event_single(&mut self.content, ctx, event));
        }
        if !self.open || !self.content.contains(event.position()) {
            return None;
        }
        let (result, _) = event_child_reporting_claim(&mut self.content, ctx, event);
        (result == EventResult::Handled).then_some(result)
    }

    fn own_pointer(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        let width = ctx.size().width;
        match p.phase {
            PointerPhase::Down => {
                if self.disabled || !presses(p) || !self.on_header(p.position, width) {
                    return EventResult::Ignored;
                }
                self.captured = true;
                ctx.capture_pointer();
                ctx.request_focus();
                // The header's own claim ends the content's link.
                if self.content.is_focused() {
                    self.content.set_focused(false);
                }
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move => {
                if self.captured {
                    ctx.set_cursor(ACTIVE_CURSOR);
                    return EventResult::Handled;
                }
                let over = !self.disabled && self.on_header(p.position, width);
                if over {
                    ctx.claim_hover();
                    ctx.set_cursor(ACTIVE_CURSOR);
                }
                if self.hovered != over {
                    self.hovered = over;
                    ctx.request_redraw();
                }
                EventResult::Ignored
            }
            PointerPhase::Up => {
                if !std::mem::take(&mut self.captured) {
                    return EventResult::Ignored;
                }
                if self.on_header(p.position, width) {
                    self.request_toggle(ctx);
                }
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                if !std::mem::take(&mut self.captured) {
                    return EventResult::Ignored;
                }
                ctx.request_redraw();
                EventResult::Handled
            }
        }
    }
}

/// The resolved disclosure palette.
struct Palette {
    surface: Color,
    title: Color,
    chevron: Color,
    ring: Color,
}

fn palette(theme: Option<&Theme>) -> Palette {
    let scheme = theme.map_or_else(color_scheme_light, |t| *t.scheme());
    Palette {
        surface: scheme.surface_container,
        title: scheme.on_surface,
        chevron: scheme.on_surface_variant,
        ring: BeuiTokens::resolve_ring(None, theme),
    }
}

/// The title style: `m.text_sm`, medium weight, in the `TitleSmall` family.
fn title_style(m: &BeuiMetrics, theme: Option<&Theme>) -> TextStyle {
    let style = label_style(m.text_sm).with_weight(FontWeight::MEDIUM);
    themed_style(style, ThemeTextType::TitleSmall, theme)
}

/// Paint a chevron in a `size` box pointing down, rotated `angle` radians
/// about `centre`.
fn draw_chevron(scene: &mut dyn PaintScene, centre: Point, size: f64, angle: f64, color: Color) {
    let arm = size * 0.25;
    let mut path = BezPath::new();
    path.move_to(Point::new(-arm, -arm * 0.5));
    path.line_to(Point::new(0.0, arm * 0.5));
    path.line_to(Point::new(arm, -arm * 0.5));
    scene.push_transform(Affine::translate(centre.to_vec2()) * Affine::rotate(angle));
    scene.stroke_path(Point::ZERO, &path, CHEVRON_STROKE, &Brush::Solid(color));
    scene.pop_transform();
}

impl Widget for DisclosureWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let m = BeuiMetrics::resolve(theme);
        let style = title_style(&m, theme);
        self.header_height = m.height_md.max(m.min_touch_target);
        let (pad_x, pad_bottom) = match self.variant {
            DisclosureVariant::Plain => (0.0, 0.0),
            DisclosureVariant::Card => (m.padding_x_input, m.padding_x_input),
        };
        self.pad_x = pad_x;
        let title = self.title.layout(ctx, &style);

        let max_w = bc.max().width;
        let inner_w = if max_w.is_finite() {
            (max_w - 2.0 * pad_x).max(0.0)
        } else {
            f64::INFINITY
        };
        // Laid out at its natural height every pass, shown or not, so the
        // reveal never re-measures it mid-flight.
        let content_bc = BoxConstraints::new(Size::ZERO, Size::new(inner_w, bc.max().height));
        let content = self.content.layout_child(ctx, &content_bc);
        self.content
            .set_origin(Point::new(pad_x, self.header_height));
        self.content_height = content.height + pad_bottom;

        let width = if max_w.is_finite() {
            max_w
        } else {
            let header_w = title.width + m.gap_sm + m.icon_size;
            header_w.max(content.width) + 2.0 * pad_x
        };
        bc.constrain(Size::new(width, self.header_height + self.band_height()))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        if !ctx.is_hovered() {
            self.hovered = false;
        }
        let theme = Theme::from_paint_ctx(ctx);
        let m = BeuiMetrics::resolve(theme);
        let colors = palette(theme);
        let reduce_motion = theme.is_some_and(|t| t.motion.reduce_motion);
        let before = self.reveal.value;
        let running = self.reveal.advance(ctx.frame_time(), reduce_motion);

        let origin = ctx.origin();
        let size = ctx.size();
        let header = Size::new(size.width, self.header_height);
        let radius = resolve_radius(m.radius_list, size.width, size.height);
        if self.variant == DisclosureVariant::Card {
            let fill = disabled_tint(colors.surface, self.disabled, DISABLED_OPACITY);
            scene.fill_rounded_rect(origin, size, radius, fill);
        }

        // The title, then the chevron after it (Plain) or at the trailing edge
        // (Card); a title too long for the row is clipped before the chevron.
        let title = self.title.size();
        let chevron = m.icon_size;
        let trailing_x = size.width - self.pad_x - chevron / 2.0;
        let chevron_x = match self.variant {
            DisclosureVariant::Plain => (title.width + m.gap_sm + chevron / 2.0).min(trailing_x),
            DisclosureVariant::Card => trailing_x,
        };
        let title_room = (chevron_x - chevron / 2.0 - m.gap_sm - self.pad_x).max(0.0);
        let title_ink = disabled_tint(colors.title, self.disabled, DISABLED_OPACITY);
        let clip_title = title.width > title_room;
        if clip_title {
            scene.push_clip(
                Point::new(origin.x + self.pad_x, origin.y),
                Size::new(title_room, self.header_height),
            );
        }
        self.title.paint(
            Point::new(
                origin.x + self.pad_x,
                origin.y + (self.header_height - title.height) / 2.0,
            ),
            title_ink,
            scene,
        );
        if clip_title {
            scene.pop_clip();
        }
        let chevron_ink = disabled_tint(
            if self.hovered {
                colors.title
            } else {
                colors.chevron
            },
            self.disabled,
            DISABLED_OPACITY,
        );
        draw_chevron(
            scene,
            Point::new(origin.x + chevron_x, origin.y + self.header_height / 2.0),
            chevron,
            self.reveal.value * std::f64::consts::PI,
            chevron_ink,
        );

        let band = self.band_height();
        if band > 0.5 {
            let band_origin = Point::new(origin.x, origin.y + self.header_height);
            let band_size = Size::new(size.width, band);
            let alpha = self.reveal.value as f32;
            scene.push_clip(band_origin, band_size);
            if alpha < 1.0 {
                scene.push_layer(band_origin, band_size, alpha);
            }
            self.content.paint_child(ctx, scene);
            if alpha < 1.0 {
                scene.pop_layer();
            }
            scene.pop_clip();
        }

        // The ring marks the header's own focus, never a focused content child's.
        if !self.disabled && ctx.is_focused_for_ring() && !self.content.holds_live_focus() {
            draw_focus_ring(scene, origin, header, radius, RING_OFFSET, colors.ring);
        }

        // The height is computed in `layout` from the reveal, so a bare frame
        // request would freeze it on the layout skip: ask for layout while it
        // moves and once more on the frame it changed (the landing and the
        // reduce-motion snap, neither of which reports "still moving").
        if running || self.reveal.value != before {
            ctx.request_layout();
        }
        if running {
            ctx.request_frame();
        }
        // The landing moves everything below the part with no rebuild: republish
        // once the geometry is final, as a scroll view does when it comes to rest.
        if !running && self.reveal.value != before {
            frust::request_semantics_refresh();
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // An accessibility Click on the header node (the widget's own node, slot
        // 0) is answered here rather than left to a synthesized tap. An action
        // aimed at a node in the content carries no slot here: it is a broadcast
        // and falls through to the content below.
        if let InputEvent::Semantics(action) = event
            && ctx.semantics_slot().is_some()
        {
            return self.answer_semantics(ctx, action);
        }
        if event.is_broadcast() {
            return route_event_single(&mut self.content, ctx, event);
        }
        if event.is_focus_routed() {
            self.content.retire_stale_focus_link();
            if self.content.holds_live_focus() {
                if self.open {
                    return self.content.event_child(ctx, event);
                }
                // Closed content keeps no keyboard: the header takes focus back.
                self.content.set_focused(false);
                ctx.request_focus();
                ctx.request_redraw();
                return EventResult::Handled;
            }
            if let InputEvent::Key(key) = event
                && !self.disabled
                && !key.repeat
                && ctx.has_focus()
                && is_activation_key(key)
            {
                self.request_toggle(ctx);
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        if !self.captured
            && let Some(result) = self.route_content(ctx, event)
        {
            return result;
        }
        self.own_pointer(ctx, event)
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let origin = ctx.origin();
        let header = AccessRect {
            x0: origin.x,
            y0: origin.y,
            x1: origin.x + ctx.size().width,
            y1: origin.y + self.header_height,
        };
        let focused = ctx.has_focus() && !self.content.holds_live_focus();
        let id = ctx.push_node(Role::Button, |node| {
            node.set_bounds(header);
            node.set_label(self.title.content());
            node.set_expanded(self.open);
            if self.disabled {
                node.set_disabled();
            } else {
                node.add_action(Action::Click);
            }
        });
        if focused {
            ctx.set_focused(id);
        }
        // A closed part publishes no content: it is neither painted nor routed.
        if self.open {
            self.content.semantics_child(ctx);
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.content);
    }

    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        if self.open {
            visitor(&self.content);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{Density, theme_with_density};
    use frust::authoring::scene::GlyphRun;
    use frust::authoring::text::TextContext;
    use frust::authoring::{CornerRadii, Rect};
    use frust::authoring::{Key, KeyEvent, Modifiers, NamedKey, PointerButton, PointerEvent};
    use std::any::Any;

    #[derive(Default)]
    struct App {
        log: Vec<&'static str>,
        toggles: Vec<bool>,
        open: bool,
        rebuilds: u32,
    }

    fn theme(density: Density, reduce_motion: bool) -> Theme {
        let mut theme = theme_with_density(density);
        theme.motion.reduce_motion = reduce_motion;
        theme
    }

    /// Counts surface fills and records glyph inks.
    #[derive(Default)]
    struct Recorder {
        fills: usize,
        clips: Vec<Size>,
        glyphs: usize,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {
            self.fills += 1;
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, _o: Point, _s: Size, _r: f64, _c: Color) {
            self.fills += 1;
        }
        fn fill_rounded_rect_radii(&mut self, _o: Point, _s: Size, _r: CornerRadii, _c: Color) {
            self.fills += 1;
        }
        fn push_clip(&mut self, _o: Point, s: Size) {
            self.clips.push(s);
        }
        fn draw_glyph_run(&mut self, _run: GlyphRun) {
            self.glyphs += 1;
        }
    }

    // ---- The bare widget ----------------------------------------------------

    fn build(view: &DisclosureView<App>) -> DisclosureWidget {
        let mut next_id = 0u64;
        view.build(&mut BuildCtx::new(&mut next_id))
    }

    fn layout(w: &mut DisclosureWidget, theme: &Theme) -> Size {
        let mut tcx = TextContext::new();
        let mut ctx =
            LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(theme as &dyn Any));
        w.layout(&mut ctx, &BoxConstraints::loose(Size::new(320.0, 600.0)))
    }

    fn paint(w: &mut DisclosureWidget, size: Size, theme: &Theme, ms: u64) -> (Recorder, bool) {
        let mut ctx = PaintCtx::for_test(Point::ZERO, size, FrameTime::from_nanos(ms * 1_000_000))
            .with_theme(theme);
        let mut rec = Recorder::default();
        w.paint(&mut ctx, &mut rec);
        (rec, ctx.needs_layout())
    }

    fn pointer(phase: PointerPhase, at: Point) -> InputEvent {
        InputEvent::Pointer(PointerEvent {
            phase,
            position: at,
            button: PointerButton::Primary,
        })
    }

    fn tap(w: &mut DisclosureWidget, size: Size, at: Point, state: &mut App) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let mut ctx = EventCtx::new(state as &mut dyn Any, Point::ZERO, size);
            w.event(&mut ctx, &pointer(phase, at));
        }
    }

    fn body() -> impl View<App> {
        frust::button::<App, _>("Inner", |s: &mut App| s.log.push("inner"))
    }

    #[test]
    fn it_starts_closed_and_a_press_opens_it() {
        let theme = theme(Density::Comfortable, true);
        let mut w = build(&disclosure("Details", body()));
        assert!(!w.is_open());
        let size = layout(&mut w, &theme);
        let mut state = App::default();
        tap(&mut w, size, Point::new(4.0, size.height / 2.0), &mut state);
        assert!(
            w.is_open(),
            "an uncontrolled press flips the widget's own flag"
        );

        let mut shown = build(&disclosure("Details", body()).default_open(true));
        assert!(shown.is_open(), "default_open sets the first value");
        assert!(layout(&mut shown, &theme).height > size.height);
    }

    #[test]
    fn the_header_height_follows_the_density() {
        let mut w = build(&disclosure("Details", body()));
        let comfortable = layout(&mut w, &theme(Density::Comfortable, false));
        assert_eq!(comfortable.height, 40.0, "closed, the part is its header");

        let touch = theme(Density::Touch, false);
        let floor = BeuiMetrics::resolve(Some(&touch)).min_touch_target;
        let size = layout(&mut w, &touch);
        assert!(floor >= 44.0 && size.height >= floor, "{size:?} vs {floor}");
    }

    #[test]
    fn plain_paints_no_surface_and_card_does() {
        let theme = theme(Density::Comfortable, false);
        let mut plain = build(&disclosure("Details", body()));
        let size = layout(&mut plain, &theme);
        let (rec, _) = paint(&mut plain, size, &theme, 0);
        assert_eq!(rec.fills, 0, "Plain has no surface");
        assert_eq!(
            rec.glyphs, 1,
            "only the title, the closed content is not painted"
        );

        let mut card = build(&disclosure("Details", body()).variant(DisclosureVariant::Card));
        let size = layout(&mut card, &theme);
        let (rec, _) = paint(&mut card, size, &theme, 0);
        assert_eq!(rec.fills, 1, "Card paints one surface");
        assert_eq!(card.pad_x, BeuiMetrics::comfortable().padding_x_input);
    }

    #[test]
    fn the_reveal_eases_without_overshoot_and_reduce_motion_snaps() {
        let theme_animated = theme(Density::Comfortable, false);
        let mut w = build(&disclosure("Details", body()));
        let size = layout(&mut w, &theme_animated);
        paint(&mut w, size, &theme_animated, 0);
        let mut state = App::default();
        tap(&mut w, size, Point::new(4.0, 10.0), &mut state);
        let mut peak = 0.0f64;
        let mut mid = false;
        for step in 0..=30 {
            let (_, needs_layout) = paint(&mut w, size, &theme_animated, 100 + step * 10);
            peak = peak.max(w.reveal.value);
            mid |= w.reveal.value > 0.0 && w.reveal.value < 1.0;
            if step < 10 {
                assert!(needs_layout, "a moving reveal asks for layout");
            }
        }
        assert!(mid, "the reveal animated");
        assert_eq!(peak, 1.0, "no overshoot");
        assert_eq!(w.reveal.value, 1.0);

        let reduced = theme(Density::Comfortable, true);
        let mut w = build(&disclosure("Details", body()));
        let closed = layout(&mut w, &reduced);
        paint(&mut w, closed, &reduced, 0);
        tap(&mut w, closed, Point::new(4.0, 10.0), &mut state);
        let (_, needs_layout) = paint(&mut w, closed, &reduced, 16);
        assert!(needs_layout, "the snap publishes its new height");
        assert_eq!(w.reveal.value, 1.0, "one frame lands the toggle");
        let open = layout(&mut w, &reduced);
        assert_eq!(open.height, closed.height + w.content_height);
        let (rec, needs_layout) = paint(&mut w, open, &reduced, 32);
        assert!(!needs_layout);
        assert_eq!(rec.clips.last().map(|s| s.height), Some(w.content_height));
    }

    #[test]
    fn closed_content_receives_no_pointer_events() {
        let theme = theme(Density::Comfortable, true);
        let mut w = build(&disclosure("Details", body()));
        layout(&mut w, &theme);
        // Hit the content's laid-out box as if the part were tall enough.
        let full = Size::new(320.0, w.header_height + w.content_height);
        let inner = Rect::from_origin_size(w.content.origin(), w.content.size()).center();
        let mut state = App::default();
        tap(&mut w, full, inner, &mut state);
        assert!(state.log.is_empty(), "closed content was routed a press");
        assert!(!w.is_open(), "a press below the header is not the header's");

        w.set_open(true);
        tap(&mut w, full, inner, &mut state);
        assert_eq!(state.log, vec!["inner"], "open content takes its press");
    }

    // ---- On a render root ---------------------------------------------------

    struct Rig<V: View<App>> {
        root: frust_core::RenderRoot<App, V>,
        state: App,
        tcx: TextContext,
        logic: fn(&mut App) -> V,
    }

    impl<V: View<App>> Rig<V> {
        fn mount(logic: fn(&mut App) -> V) -> Self {
            let mut rig = Rig {
                root: frust_core::RenderRoot::new(),
                state: App::default(),
                tcx: TextContext::new(),
                logic,
            };
            rig.root
                .set_theme(Box::new(theme(Density::Comfortable, true)));
            rig.frame();
            rig
        }

        /// Rebuild, lay out, paint (the reveal lands under reduce motion), lay
        /// out again for the new height.
        fn frame(&mut self) {
            self.root.rebuild(&mut self.logic, &mut self.state);
            let window = Size::new(320.0, 800.0);
            self.root
                .layout_with_text(window, &mut self.tcx as &mut dyn Any);
            self.root
                .paint(&mut Recorder::default(), FrameTime::from_nanos(0));
            self.root
                .layout_with_text(window, &mut self.tcx as &mut dyn Any);
        }

        fn tap(&mut self, at: Point) {
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                self.root.event(&mut self.state, &pointer(phase, at));
            }
            self.frame();
        }

        fn key(&mut self, key: Key) {
            self.root.event(
                &mut self.state,
                &InputEvent::Key(KeyEvent {
                    key,
                    modifiers: Modifiers::default(),
                    repeat: false,
                }),
            );
            self.frame();
        }

        /// Every disclosure's bounds, top to bottom.
        fn headers(&self) -> Vec<Rect> {
            let mut found: Vec<_> = self
                .root
                .inspect()
                .into_iter()
                .filter(|n| n.type_name.ends_with("::DisclosureWidget"))
                .map(|n| n.bounds)
                .collect();
            found.sort_by(|a, b| a.y0.total_cmp(&b.y0));
            found
        }

        /// A point on header `index`.
        fn header(&self, index: usize) -> Point {
            let r = self.headers()[index];
            Point::new(r.x0 + 4.0, r.y0 + 10.0)
        }

        /// Each published header: its label and expanded flag.
        fn expanded(&self) -> Vec<(String, Option<bool>)> {
            self.root
                .semantics()
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::Button && n.is_expanded().is_some())
                .map(|(_, n)| (n.label().unwrap_or("").to_owned(), n.is_expanded()))
                .collect()
        }

        /// Whether a node labelled `label` is published.
        fn publishes(&self, label: &str) -> bool {
            self.root
                .semantics()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some(label))
        }

        /// The label of the node holding focus.
        fn focused(&self) -> Option<String> {
            let update = self.root.semantics();
            let focus = update.focus?;
            update
                .nodes
                .iter()
                .find(|(id, _)| *id == focus)
                .and_then(|(_, n)| n.label().map(str::to_owned))
        }
    }

    fn uncontrolled(s: &mut App) -> DisclosureView<App> {
        s.rebuilds += 1;
        disclosure("Details", body()).on_toggle(|s: &mut App, open| s.toggles.push(open))
    }

    #[test]
    fn an_uncontrolled_part_stays_open_across_parent_rebuilds() {
        let mut rig = Rig::mount(uncontrolled);
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(false))]);
        let at = rig.header(0);
        rig.tap(at);
        assert_eq!(rig.state.toggles, vec![true]);
        let rebuilds = rig.state.rebuilds;
        rig.frame();
        rig.frame();
        assert!(rig.state.rebuilds > rebuilds, "the parent rebuilt");
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(true))]);
        assert!(rig.publishes("Inner"), "open content is published");
    }

    #[test]
    fn a_toggle_asks_the_shells_to_republish_semantics() {
        // An uncontrolled toggle rebuilds nothing and only changes layout, which
        // does not republish the accessibility tree by itself: without a refresh
        // request the shells keep the old tree (no revealed content, stale
        // expanded flag) until something else republishes.
        let mut rig = Rig::mount(uncontrolled);
        let at = rig.header(0);
        let before = frust_core::semantics_refresh_generation();
        rig.tap(at);
        assert!(
            frust_core::semantics_refresh_generation() > before,
            "opening requests a semantics refresh"
        );
        let opened = frust_core::semantics_refresh_generation();
        rig.tap(at);
        assert!(
            frust_core::semantics_refresh_generation() > opened,
            "closing requests a semantics refresh"
        );
    }

    #[test]
    fn a_controlled_part_reports_and_waits_for_the_app() {
        fn view(s: &mut App) -> DisclosureView<App> {
            disclosure("Details", body())
                .open(s.open)
                .on_toggle(|s: &mut App, open| s.toggles.push(open))
        }
        let mut rig = Rig::mount(view);
        let at = rig.header(0);
        rig.tap(at);
        assert_eq!(rig.state.toggles, vec![true], "the request is reported");
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(false))]);
        assert!(!rig.publishes("Inner"));

        rig.state.open = true;
        rig.frame();
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(true))]);
        assert!(rig.publishes("Inner"));
        rig.tap(at);
        assert_eq!(rig.state.toggles, vec![true, false]);
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(true))]);
    }

    #[test]
    fn two_parts_on_a_page_are_independent() {
        fn view(_: &mut App) -> impl View<App> + use<> {
            frust::column().children((
                disclosure::<App, _>("First", frust::text("One")),
                disclosure::<App, _>("Second", frust::text("Two")),
            ))
        }
        let mut rig = Rig::mount(view);
        let second = rig.header(1);
        rig.tap(second);
        assert_eq!(
            rig.expanded(),
            vec![
                ("First".to_owned(), Some(false)),
                ("Second".to_owned(), Some(true))
            ]
        );
        let first = rig.header(0);
        rig.tap(first);
        assert_eq!(
            rig.expanded(),
            vec![
                ("First".to_owned(), Some(true)),
                ("Second".to_owned(), Some(true))
            ]
        );
    }

    fn with_trailing(_: &mut App) -> impl View<App> + use<> {
        frust::column().children((
            disclosure::<App, _>("Details", body()),
            frust::button::<App, _>("After", |s: &mut App| s.log.push("after")),
        ))
    }

    #[test]
    fn enter_and_space_toggle_with_focus_kept_on_the_header() {
        let mut rig = Rig::mount(with_trailing);
        rig.key(Key::Named(NamedKey::Tab));
        assert_eq!(rig.focused().as_deref(), Some("Details"));
        rig.key(Key::Named(NamedKey::Enter));
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(true))]);
        assert_eq!(rig.focused().as_deref(), Some("Details"), "focus stays");
        rig.key(Key::Character(" ".into()));
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(false))]);
        assert_eq!(rig.focused().as_deref(), Some("Details"));
    }

    #[test]
    fn tab_enters_the_content_only_while_open() {
        let mut rig = Rig::mount(with_trailing);
        let mut stops = Vec::new();
        for _ in 0..2 {
            rig.key(Key::Named(NamedKey::Tab));
            stops.push(rig.focused().unwrap_or_default());
        }
        assert_eq!(
            stops,
            vec!["Details", "After"],
            "closed: the content is skipped"
        );

        let at = rig.header(0);
        rig.tap(at);
        rig.key(Key::Named(NamedKey::Tab));
        let mut stops = vec![rig.focused().unwrap_or_default()];
        for _ in 0..2 {
            rig.key(Key::Named(NamedKey::Tab));
            stops.push(rig.focused().unwrap_or_default());
        }
        assert_eq!(
            stops,
            vec!["Inner", "After", "Details"],
            "open: header, content"
        );
        rig.key(Key::Named(NamedKey::Tab));
        rig.key(Key::Named(NamedKey::Enter));
        assert_eq!(
            rig.state.log,
            vec!["inner"],
            "Enter reaches the focused content"
        );
    }

    #[test]
    fn closed_content_is_absent_from_semantics() {
        let mut rig = Rig::mount(uncontrolled);
        assert!(rig.publishes("Details"));
        assert!(!rig.publishes("Inner"), "closed content is not published");
        let at = rig.header(0);
        rig.tap(at);
        assert!(rig.publishes("Inner"));
        rig.tap(at);
        assert!(!rig.publishes("Inner"));
    }

    #[test]
    fn a_disabled_header_neither_toggles_nor_takes_a_tab_stop() {
        fn view(_: &mut App) -> DisclosureView<App> {
            disclosure("Details", body())
                .disabled(true)
                .on_toggle(|s: &mut App, open| s.toggles.push(open))
        }
        let mut rig = Rig::mount(view);
        let at = rig.header(0);
        rig.tap(at);
        rig.key(Key::Named(NamedKey::Tab));
        assert!(rig.state.toggles.is_empty());
        assert_ne!(rig.focused().as_deref(), Some("Details"));
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(false))]);
    }

    // ---- Accessibility Click ------------------------------------------------

    fn a11y_click(w: &mut DisclosureWidget, size: Size, state: &mut App) -> EventResult {
        let action = SemanticsAction {
            target: frust::accesskit::NodeId(0),
            action: Action::Click,
            data: None,
        };
        let mut ctx =
            EventCtx::new(state as &mut dyn Any, Point::ZERO, size).with_semantics_slot(0);
        w.event(&mut ctx, &InputEvent::Semantics(action))
    }

    #[test]
    fn an_accessibility_click_toggles_an_uncontrolled_part() {
        let theme = theme(Density::Comfortable, true);
        let mut w = build(&disclosure("Details", body()));
        let size = layout(&mut w, &theme);
        let mut state = App::default();
        let before = frust_core::semantics_refresh_generation();
        assert_eq!(a11y_click(&mut w, size, &mut state), EventResult::Handled);
        assert!(w.is_open());
        assert!(frust_core::semantics_refresh_generation() > before);
        assert_eq!(a11y_click(&mut w, size, &mut state), EventResult::Handled);
        assert!(!w.is_open());
    }

    fn slider_inside(_: &mut App) -> DisclosureView<App> {
        disclosure(
            "Details",
            crate::components::range_slider::range_slider(50.0, |s: &mut App, _| {
                s.log.push("slid")
            }),
        )
        .default_open(true)
    }

    #[test]
    fn an_action_aimed_at_the_content_still_reaches_it() {
        let mut rig = Rig::mount(slider_inside);
        let node = |rig: &Rig<DisclosureView<App>>, role: Role| {
            rig.root
                .semantics()
                .nodes
                .iter()
                .find(|(_, n)| n.role() == role)
                .map(|(id, _)| *id)
                .expect("node published")
        };
        let slider = node(&rig, Role::Slider);
        rig.root
            .perform_accessibility_action(&mut rig.state, slider, Action::Increment);
        assert_eq!(
            rig.state.log,
            vec!["slid"],
            "the content's own action is routed to it"
        );

        let header = node(&rig, Role::Button);
        rig.root
            .perform_accessibility_action(&mut rig.state, header, Action::Click);
        rig.frame();
        assert_eq!(rig.expanded(), vec![("Details".to_owned(), Some(false))]);
    }

    #[test]
    fn an_accessibility_click_is_ignored_when_disabled() {
        let theme = theme(Density::Comfortable, true);
        let mut w = build(&disclosure("Details", body()).disabled(true));
        let size = layout(&mut w, &theme);
        let mut state = App::default();
        assert_eq!(a11y_click(&mut w, size, &mut state), EventResult::Ignored);
        assert!(!w.is_open());
    }

    #[test]
    fn an_accessibility_click_on_a_controlled_part_reports_and_waits() {
        let theme = theme(Density::Comfortable, true);
        let view = disclosure("Details", body())
            .open(false)
            .on_toggle(|s: &mut App, open| s.toggles.push(open));
        let mut w = build(&view);
        let size = layout(&mut w, &theme);
        let mut state = App::default();
        assert_eq!(a11y_click(&mut w, size, &mut state), EventResult::Handled);
        assert_eq!(state.toggles, vec![true]);
        assert!(!w.is_open(), "the app owns the value");
    }
}
