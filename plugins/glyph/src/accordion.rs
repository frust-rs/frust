//! [`accordion`]/[`AccordionView`]: a disclosure panel — a pressable header row
//! (title + a chevron that rotates 90° as it opens) over a height-animated body
//! child view (the Glyph design system's `.accordion`). **Controlled**:
//! the caller owns the `open: bool` and receives `on_toggle` on a header
//! press; the widget never mutates its own open state (the same never-self-
//! mutating contract `crate::material::navbar` uses).
//!
//! # Content-size-independent height reveal
//!
//! The body child is **always laid out at its full natural height** and stays
//! laid out throughout; the reveal is a `0..1` fraction of that measured height
//! applied two ways — the widget's reported height is `header + fraction ·
//! body_height` (layout), and the body is drawn under a clip of that same
//! revealed band (paint). So the animation never depends on the child's content
//! or re-measures it mid-flight.
//!
//! The reveal is driven by an implicit tween ([`RevealDriver`]): a fresh
//! `0..1` [`AnimationController`] launched from the current value on each
//! toggle, over the theme's `motion.durations.base` (220ms) with the
//! `motion.easing.spatial` curve — the design system's "220ms spatial" timing.
//! Because the animation clock lives on [`PaintCtx`] (not [`LayoutCtx`]), the
//! reveal is advanced during paint and the freshest value is read by the next
//! layout pass — but the *height* this widget reports is computed from that
//! value in `layout`, so a paint-only `request_frame` is not enough: on the
//! mobile intra-frame layout skip (`docs/ARCHITECTURE.md`'s Frame gate),
//! layout never re-runs just because paint asked for another frame, and the
//! revealed height would freeze until something else dirtied the tree. While
//! the reveal driver is still animating, `paint` calls `PaintCtx::request_layout`
//! (which implies `request_frame`), forcing the next frame's layout to re-run
//! and pick up the freshly-advanced value. That alone would still miss the
//! driver's *landing* frame — `AnimationController::advance` reports `false`
//! on the very pass that snaps the value onto its target — so `paint` also
//! compares the fraction against what it read on the previous call and
//! requests one more relayout whenever they differ, which covers the landing
//! pass and the `reduce_motion` snap (which otherwise requests neither) with
//! the same rule.
//!
//! # Header slots
//!
//! The header can carry a [`.leading(..)`](AccordionView::leading) view (before
//! the title), a [`.count(..)`](AccordionView::count) label (directly after the
//! title, in the muted `on_surface_variant` colour) and a
//! [`.trailing(..)`](AccordionView::trailing) view (at the trailing edge,
//! before the chevron). The leading view and the count sit inside the toggle
//! area (a press on them toggles unless the leading child handles it itself).
//! The trailing slot is **outside** the toggle area: a press inside its bounds
//! goes to its children only and never toggles. The title is a single ellipsized
//! line that takes the width the slots and the chevron leave; the header grows
//! to fit a taller slot but never drops below the no-slot height.
//!
//! # Token resolution
//!
//! - **container** = `surface_container` fill + `outline` border,
//!   `shape.medium` corner; header/body split by an `outline_variant` hairline.
//! - **title** = `on_surface`; **chevron** = `on_surface_variant`.
//! - **title family** = the `titleSmall` type-scale role, read at layout (IBM
//!   Plex Mono under Glyph's own scale), so a theme swap reshapes the title
//!   (see `crate::badge`'s Typeface section).
//!
//! Unthemed, each falls back to the literal Glyph **dark** constant (the
//! family to Glyph's IBM Plex Mono stack).

use crate::badge::LayoutGuard;
use std::rc::Rc;
use std::time::Duration;

use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, TextContext, TextLayout, TextOverflow, TextStyle,
};
use frust::authoring::{Action, Role};
use frust::authoring::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, PointerPhase, SemanticsCtx, View, Widget, any,
};
use frust::{AnimationController, Curve, FrameTime, Tween};
use frust::{ShapeScale, Theme};
use kurbo::{Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

use crate::press::presses;
use crate::slot::reconcile_view_slot;

/// Corner-rounding tolerance for the container border stroke.
const PATH_TOLERANCE: f64 = 0.1;
/// Header horizontal padding, in logical px.
const HEADER_PAD_X: f64 = 16.0;
/// Header vertical padding, in logical px.
const HEADER_PAD_Y: f64 = 14.0;
/// Body padding on all four edges, in logical px.
const BODY_PAD: f64 = 16.0;
/// Container border width, in logical px.
const BORDER_WIDTH: f64 = 1.0;
/// Header/body divider (hairline) width, in logical px.
const DIVIDER_WIDTH: f64 = 1.0;
/// The chevron's arm length, in logical px.
const CHEVRON_ARM: f64 = 4.5;
/// The chevron stroke width, in logical px.
const CHEVRON_WIDTH: f64 = 1.5;
/// Title font size, in logical px.
const TITLE_SIZE: f32 = 13.5;
/// Gap between adjacent header pieces (leading, title, count, trailing), in
/// logical px.
const SLOT_GAP: f64 = 8.0;
/// Vertical padding around a taller header slot, in logical px.
const SLOT_PAD_Y: f64 = 8.0;
/// Space kept between the header content and the chevron, in logical px.
const CHEVRON_GAP: f64 = 12.0;
/// Reveal-animation fallback duration when no theme is threaded.
const FALLBACK_DURATION: Duration = Duration::from_millis(220);

/// Unthemed corner-radius fallback — Glyph `--radius-md` (10px).
const RADIUS_FALLBACK: f64 = 10.0;

// ---- Unthemed fallback constants (Glyph **dark** values) ---------------

const BG: Color = Color::from_rgb8(0x16, 0x1a, 0x23); // bg-surface
const BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44); // outline
const DIVIDER: Color = Color::from_rgb8(0x2a, 0x2d, 0x33); // outline-variant
const TITLE_FG: Color = Color::from_rgb8(0xf2, 0xea, 0xd9); // fg
const CHEVRON_FG: Color = Color::from_rgb8(0xa3, 0x9c, 0x88); // fg-muted

/// An implicit reveal driver: a `0..1` fraction tweened from its current value
/// to a new target whenever the target changes, over a per-toggle-fresh
/// [`AnimationController`]. Settles exactly on the target (see the module
/// docs). A degenerate zero-duration controller keeps `value()` reading the
/// initial fraction until the first real toggle.
struct RevealDriver {
    target: f64,
    driving_target: f64,
    tween: Tween<f64>,
    driver: AnimationController,
}

impl RevealDriver {
    fn new(initial: f64) -> Self {
        Self {
            target: initial,
            driving_target: initial,
            tween: Tween::new(initial, initial),
            driver: AnimationController::new(Duration::ZERO),
        }
    }

    fn value(&self) -> f64 {
        self.tween.lerp(self.driver.value_clamped())
    }

    fn set_target(&mut self, target: f64) {
        self.target = target;
    }

    /// Snap immediately to the target (reduce-motion path).
    fn snap(&mut self) {
        self.tween = Tween::new(self.target, self.target);
        self.driving_target = self.target;
        self.driver = AnimationController::new(Duration::ZERO);
    }

    /// Advance one frame; launches a fresh driver on a pending retarget.
    fn advance(&mut self, now: FrameTime, dur: Duration, curve: Curve) -> bool {
        if self.target != self.driving_target {
            let from = self.value();
            self.tween = Tween::new(from, self.target);
            self.driving_target = self.target;
            self.driver = AnimationController::new(dur).with_curve(curve);
            self.driver.forward();
        }
        self.driver.advance(now)
    }
}

/// A view-held, typed toggle callback (erased on build).
type OnToggle<State> = Rc<dyn Fn(&mut State)>;

/// A declarative disclosure accordion. See the [module docs](self).
pub struct AccordionView<State: 'static> {
    title: String,
    open: bool,
    body: AnyView<State>,
    on_toggle: Option<OnToggle<State>>,
    leading: Option<AnyView<State>>,
    count: Option<String>,
    trailing: Option<AnyView<State>>,
}

/// Create an accordion with a header `title` over `body`. Controlled: pass the
/// current [`.open(bool)`](AccordionView::open) and handle
/// [`.on_toggle(..)`](AccordionView::on_toggle).
pub fn accordion<State: 'static, V: View<State>>(
    title: impl Into<String>,
    body: V,
) -> AccordionView<State> {
    AccordionView {
        title: title.into(),
        open: false,
        body: any(body),
        on_toggle: None,
        leading: None,
        count: None,
        trailing: None,
    }
}

impl<State: 'static> AccordionView<State> {
    /// Set the (app-owned) open state.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Fire `on_toggle` on a header press (release inside the header). The
    /// widget never flips `open` itself — the app feeds the new value back in.
    pub fn on_toggle<F: Fn(&mut State) + 'static>(mut self, on_toggle: F) -> Self {
        self.on_toggle = Some(Rc::new(on_toggle));
        self
    }

    /// A view laid out before the title, vertically centred in the header.
    /// Inside the toggle area: a press on it toggles unless the view itself
    /// handles the press.
    pub fn leading(mut self, leading: impl View<State>) -> Self {
        self.leading = Some(any(leading));
        self
    }

    /// A dim count label directly after the title, in the muted text colour.
    /// Inside the toggle area; appended to the header's accessible label.
    pub fn count(mut self, count: impl Into<String>) -> Self {
        self.count = Some(count.into());
        self
    }

    /// A view at the header's trailing edge, before the chevron. **Outside**
    /// the toggle area: a press inside its bounds goes to its children and
    /// never toggles the group.
    pub fn trailing(mut self, trailing: impl View<State>) -> Self {
        self.trailing = Some(any(trailing));
        self
    }
}

/// A minimal retained text run, optionally one ellipsized line — see
/// [`super::badge`]'s `GlyphLabel`.
struct GlyphLabel {
    content: String,
    layout: Option<TextLayout>,
    guard: LayoutGuard,
    /// Whether the cached layout was the one-line ellipsized form.
    single_line: bool,
}

impl GlyphLabel {
    fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            layout: None,
            guard: LayoutGuard::default(),
            single_line: false,
        }
    }

    fn set_content(&mut self, content: impl Into<String>) {
        let content = content.into();
        if self.content != content {
            self.content = content;
            self.layout = None;
        }
    }

    /// Lay the run out. `single_line` caps it at one ellipsized line; otherwise
    /// it wraps in `max_width` exactly as an unbounded run does.
    fn layout(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        max_width: Option<f32>,
        single_line: bool,
    ) -> Size {
        if let Some(cached) = &self.layout
            && self.single_line == single_line
            && self.guard.matches(style, max_width)
        {
            return cached.size();
        }
        let stamp = LayoutGuard::stamp(style);
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = if single_line {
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
        self.single_line = single_line;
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

/// The retained widget for an [`AccordionView`].
pub struct AccordionWidget {
    title: GlyphLabel,
    title_text: String,
    title_size: Size,
    /// The muted count label after the title, when set.
    count: Option<GlyphLabel>,
    count_size: Size,
    /// Header x of the title and of the count label (set in layout).
    title_x: f64,
    count_x: f64,
    leading: Option<ChildPod>,
    trailing: Option<ChildPod>,
    body: ChildPod,
    open: bool,
    on_toggle: Option<frust::authoring::ErasedCallback>,
    reveal: RevealDriver,
    /// The latest reveal fraction, updated in paint and read by layout.
    reveal_value: f64,
    /// The measured header height (set in layout).
    header_height: f64,
    /// The measured full body height (set in layout).
    body_full_height: f64,
    /// Header press bookkeeping (fire-on-up-inside the header).
    pressed: bool,
    captured: bool,
}

impl<State: 'static> View<State> for AccordionView<State> {
    type Element = AccordionWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> AccordionWidget {
        AccordionWidget {
            title: GlyphLabel::new(self.title.clone()),
            title_text: self.title.clone(),
            title_size: Size::ZERO,
            count: self.count.clone().map(GlyphLabel::new),
            count_size: Size::ZERO,
            title_x: HEADER_PAD_X,
            count_x: HEADER_PAD_X,
            leading: self
                .leading
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            trailing: self
                .trailing
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            body: frust::authoring::build_child(&self.body, ctx),
            open: self.open,
            on_toggle: self
                .on_toggle
                .as_ref()
                .map(frust::authoring::erase_callback),
            reveal: RevealDriver::new(if self.open { 1.0 } else { 0.0 }),
            reveal_value: if self.open { 1.0 } else { 0.0 },
            header_height: 0.0,
            body_full_height: 0.0,
            pressed: false,
            captured: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut AccordionWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.title != self.title {
            element.title.set_content(self.title.clone());
            element.title_text = self.title.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.open != self.open {
            element.open = self.open;
            element.reveal.set_target(if self.open { 1.0 } else { 0.0 });
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.count != self.count {
            element.count = self.count.clone().map(GlyphLabel::new);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags |= reconcile_view_slot(
            prev.leading.as_ref(),
            self.leading.as_ref(),
            &mut element.leading,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.trailing.as_ref(),
            self.trailing.as_ref(),
            &mut element.trailing,
            ctx,
        );
        element.on_toggle = self
            .on_toggle
            .as_ref()
            .map(frust::authoring::erase_callback);
        flags |= frust::authoring::rebuild_child(&prev.body, &self.body, &mut element.body, ctx);
        flags
    }

    fn teardown(&self, element: &mut AccordionWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(v), Some(p)) = (&self.leading, element.leading.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (&self.trailing, element.trailing.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        frust::authoring::teardown_child(&self.body, &mut element.body, ctx);
    }
}

/// Glyph's UI face stack (IBM Plex Mono): the title's unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// The title's style; family from the theme's `titleSmall` role.
fn title_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(TITLE_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.title_small.family.clone()))
        .with_weight(FontWeight::MEDIUM)
}

/// The count label's style: the title's face, regular weight, muted colour.
fn count_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    title_style(theme, color).with_weight(FontWeight::REGULAR)
}

/// Resolve `(bg, border, divider, title, chevron)`.
fn resolve_colors(theme: Option<&Theme>) -> (Color, Color, Color, Color, Color) {
    match theme {
        Some(theme) => {
            let s = theme.scheme();
            (
                s.surface_container,
                s.outline,
                s.outline_variant,
                s.on_surface,
                s.on_surface_variant,
            )
        }
        None => (BG, BORDER, DIVIDER, TITLE_FG, CHEVRON_FG),
    }
}

fn resolve_radius(theme: Option<&Theme>, size: Size) -> f64 {
    match theme {
        Some(theme) => ShapeScale::resolve(theme.shape.medium, size.width, size.height),
        None => RADIUS_FALLBACK,
    }
}

impl AccordionWidget {
    /// The child pod (leading, trailing or body) holding the active gesture.
    fn active_pod(&mut self) -> Option<&mut ChildPod> {
        [
            self.leading.as_mut(),
            self.trailing.as_mut(),
            Some(&mut self.body),
        ]
        .into_iter()
        .flatten()
        .find(|pod| pod.is_active())
    }

    /// Route a non-toggle event to the leading slot, the trailing slot and the
    /// body in turn; the first to handle it wins. Broadcasts reach all three. A
    /// gesture a child captured goes to that child alone, wherever the pointer
    /// is (the rule `route_event` documents).
    fn route_to_children(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if !event.is_broadcast()
            && !event.is_focus_routed()
            && let Some(pod) = self.active_pod()
        {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        if let Some(pod) = self.leading.as_mut()
            && frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled
        {
            return EventResult::Handled;
        }
        if let Some(pod) = self.trailing.as_mut()
            && frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled
        {
            return EventResult::Handled;
        }
        frust::authoring::route_event_single(&mut self.body, ctx, event)
    }
}

impl Widget for AccordionWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let (_, _, _, title_c, muted_c) = resolve_colors(theme);
        let title_style = title_style(theme, title_c);
        let count_style = count_style(theme, muted_c);

        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            320.0
        };

        // Header pieces, left to right: leading | title | count | trailing |
        // chevron. The slots are measured first; the title takes what is left.
        let mut cursor = HEADER_PAD_X;
        let mut right = width - HEADER_PAD_X - CHEVRON_ARM * 2.0 - CHEVRON_GAP;
        let mut leading_h = 0.0;
        let mut trailing_h = 0.0;
        if let Some(pod) = self.leading.as_mut() {
            let max_w = (right - cursor).max(0.0);
            let size = pod.layout_child(
                ctx,
                &BoxConstraints::new(Size::ZERO, Size::new(max_w, f64::INFINITY)),
            );
            leading_h = size.height;
            pod.set_origin(Point::new(cursor, 0.0));
            cursor += size.width + SLOT_GAP;
        }
        if let Some(pod) = self.trailing.as_mut() {
            let max_w = (right - cursor).max(0.0);
            let size = pod.layout_child(
                ctx,
                &BoxConstraints::new(Size::ZERO, Size::new(max_w, f64::INFINITY)),
            );
            trailing_h = size.height;
            pod.set_origin(Point::new(right - size.width, 0.0));
            right -= size.width + SLOT_GAP;
        }
        if let Some(count) = self.count.as_mut() {
            let max_w = ((right - cursor) / 2.0).max(20.0) as f32;
            self.count_size = count.layout(ctx, &count_style, Some(max_w), true);
            right -= f64::from(self.count_size.width as f32) + SLOT_GAP;
        } else {
            self.count_size = Size::ZERO;
        }

        // With any header slot or count, the title is one ellipsized line in the
        // width that remains; with none it lays out as it always did.
        let slotted = self.leading.is_some() || self.trailing.is_some() || self.count.is_some();
        let title_max = (right - cursor).max(20.0) as f32;
        self.title_size = self
            .title
            .layout(ctx, &title_style, Some(title_max), slotted);
        self.title_x = cursor;
        self.count_x = cursor + self.title_size.width + SLOT_GAP;

        // Header height: today's height, grown to fit a taller slot.
        let text_h = self.title_size.height.max(self.count_size.height);
        self.header_height = (text_h + HEADER_PAD_Y * 2.0)
            .max(leading_h + SLOT_PAD_Y * 2.0)
            .max(trailing_h + SLOT_PAD_Y * 2.0);
        if let Some(pod) = self.leading.as_mut() {
            let x = pod.origin().x;
            pod.set_origin(Point::new(
                x,
                (self.header_height - pod.size().height) / 2.0,
            ));
        }
        if let Some(pod) = self.trailing.as_mut() {
            let x = pod.origin().x;
            pod.set_origin(Point::new(
                x,
                (self.header_height - pod.size().height) / 2.0,
            ));
        }

        // The body is always laid out at its full natural height.
        let body_max_w = (width - BODY_PAD * 2.0).max(0.0);
        let body_bc = BoxConstraints::new(Size::ZERO, Size::new(body_max_w, f64::INFINITY));
        let body_size = self.body.layout_child(ctx, &body_bc);
        self.body_full_height = body_size.height + BODY_PAD * 2.0;
        self.body
            .set_origin(Point::new(BODY_PAD, self.header_height + BODY_PAD));

        let revealed = self.reveal_value * self.body_full_height;
        let height = self.header_height + revealed;
        bc.constrain(Size::new(width, height))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (bg, border, divider, _title_c, chevron_c) = resolve_colors(theme);
        let radius = resolve_radius(theme, ctx.size());
        let reduce_motion = theme.map(|t| t.motion.reduce_motion).unwrap_or(false);
        let (dur, curve) = theme
            .map(|t| {
                (
                    Duration::from_secs_f64(t.motion.durations.base / 1000.0),
                    t.motion.easing.spatial,
                )
            })
            .unwrap_or((FALLBACK_DURATION, Curve::EaseInOut));

        // Advance the reveal (clock lives here). reduce_motion snaps. While
        // still animating, request layout (not just another frame) — the
        // revealed height is computed in `layout` from `reveal_value`, so the
        // mobile intra-frame layout skip needs an explicit relayout request
        // to keep the height tracking the animation (see the module docs'
        // "Content-size-independent height reveal" section). Gating solely
        // on `advance`'s return would miss its *landing* frame:
        // `AnimationController::advance` reports `false` on the very pass
        // that snaps the value onto its target, so a before/after comparison
        // catches that pass (and the reduce-motion snap) with one rule; the
        // truthy-`advance` request above still matters on its own — a
        // seeding frame (zero elapsed time) can report "still animating"
        // with no value movement at all, and only that request keeps the
        // frame pump alive for it.
        let reveal_before = self.reveal_value;
        if reduce_motion {
            self.reveal.snap();
        } else if self.reveal.advance(ctx.frame_time(), dur, curve) {
            ctx.request_layout();
        }
        self.reveal_value = self.reveal.value().clamp(0.0, 1.0);
        if self.reveal_value != reveal_before {
            ctx.request_layout();
        }

        let o = ctx.origin();
        let size = ctx.size();

        // Container fill + body clip (only the revealed band shows the body).
        scene.fill_rounded_rect(o, size, radius, bg);

        let revealed = self.reveal_value * self.body_full_height;
        if revealed > 0.5 {
            scene.push_clip(
                Point::new(o.x, o.y + self.header_height),
                Size::new(size.width, revealed),
            );
            self.body.paint_child(ctx, scene);
            scene.pop_clip();

            // Divider between header and body.
            scene.stroke_line(
                Point::new(o.x, o.y + self.header_height),
                Point::new(o.x + size.width, o.y + self.header_height),
                DIVIDER_WIDTH,
                divider,
            );
        }

        // Header title.
        let title_y = o.y + (self.header_height - self.title_size.height) / 2.0;
        self.title
            .paint(Point::new(o.x + self.title_x, title_y), scene);
        if let Some(count) = &self.count {
            let count_y = o.y + (self.header_height - self.count_size.height) / 2.0;
            count.paint(Point::new(o.x + self.count_x, count_y), scene);
        }
        if let Some(pod) = self.leading.as_mut() {
            pod.paint_child(ctx, scene);
        }
        if let Some(pod) = self.trailing.as_mut() {
            pod.paint_child(ctx, scene);
        }

        // Chevron, rotated by reveal · 90° (points right when closed, down when
        // open).
        let cx = o.x + size.width - HEADER_PAD_X - CHEVRON_ARM;
        let cy = o.y + self.header_height / 2.0;
        let angle = self.reveal_value * std::f64::consts::FRAC_PI_2;
        draw_chevron(scene, Point::new(cx, cy), angle, chevron_c);

        // Container border on top.
        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, size), radius);
        let path = rr.to_path(PATH_TOLERANCE);
        scene.stroke_path(o, &path, BORDER_WIDTH, &Brush::Solid(border));
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        // Only the header row (minus the trailing slot) is the toggle target; a
        // pointer below it (in the revealed body) routes to the body child.
        let InputEvent::Pointer(p) = event else {
            // Focus-routed events and broadcasts reach the slots and the body;
            // a focus-routed one goes only to the child holding the focus.
            return self.route_to_children(ctx, event);
        };
        let in_trailing = self
            .trailing
            .as_ref()
            .is_some_and(|pod| pod.contains(p.position));
        let in_header = p.position.y < self.header_height && !in_trailing;
        // A gesture a child (leading, trailing or body) captured keeps every
        // event until it ends, wherever the pointer is, ahead of any hit test.
        // The header's own toggle press is the accordion's capture, not a
        // child's, and is handled below.
        if !self.captured
            && let Some(pod) = self.active_pod()
        {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        // With no capture held, the trailing slot owns every pointer event
        // inside its bounds: the press never toggles, and an inert spot in it
        // simply does nothing.
        if let Some(pod) = self.trailing.as_mut()
            && !self.captured
            && in_trailing
        {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        match p.phase {
            PointerPhase::Down => {
                // The leading view gets the press first: a tap on it toggles
                // unless the child itself handles the press.
                if let Some(pod) = self.leading.as_mut()
                    && frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled
                {
                    return EventResult::Handled;
                }
                // Only a primary press works the header toggle; a secondary
                // press falls through to the body like an out-of-header one.
                if presses(p) && in_header && self.on_toggle.is_some() {
                    self.pressed = true;
                    self.captured = true;
                    ctx.capture_pointer();
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                frust::authoring::route_event_single(&mut self.body, ctx, event)
            }
            PointerPhase::Move => {
                if !self.captured {
                    return self.route_to_children(ctx, event);
                }
                let inside = in_header;
                if inside != self.pressed {
                    self.pressed = inside;
                    ctx.request_redraw();
                }
                EventResult::Handled
            }
            PointerPhase::Up => {
                if !self.captured {
                    return self.route_to_children(ctx, event);
                }
                self.captured = false;
                let fired = in_header;
                self.pressed = false;
                if fired && let Some(cb) = self.on_toggle.as_mut() {
                    cb(ctx);
                }
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                if self.captured {
                    self.captured = false;
                    self.pressed = false;
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                self.route_to_children(ctx, event)
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        // Slot children keep their own nodes, in reading order: leading, the
        // header button (with the body), trailing.
        if let Some(pod) = &self.leading {
            pod.semantics_child(ctx);
        }
        ctx.push_container(
            Role::Button,
            |node| {
                match &self.count {
                    Some(count) => node.set_label(format!("{} {}", self.title_text, count.content)),
                    None => node.set_label(self.title_text.as_str()),
                }
                node.set_expanded(self.open);
                node.add_action(Action::Click);
            },
            |ctx| {
                // The body's semantics is forwarded regardless of reveal state
                // (a collapsed section still contributes its subtree — the
                // silent-drop rule; hidden state is the platform's concern).
                self.body.semantics_child(ctx);
            },
        );
        if let Some(pod) = &self.trailing {
            pod.semantics_child(ctx);
        }
    }

    frust::authoring::visit_children!(leading, trailing, body);
}

/// Draw a chevron centered at `center`, rotated `angle` radians clockwise (0 =
/// pointing right `>`, `FRAC_PI_2` = pointing down `v`).
fn draw_chevron(scene: &mut dyn PaintScene, center: Point, angle: f64, color: Color) {
    let (s, c) = angle.sin_cos();
    let rot = |dx: f64, dy: f64| Point::new(center.x + dx * c - dy * s, center.y + dx * s + dy * c);
    let top = rot(-CHEVRON_ARM, -CHEVRON_ARM);
    let tip = rot(CHEVRON_ARM, 0.0);
    let bottom = rot(-CHEVRON_ARM, CHEVRON_ARM);
    scene.stroke_line(top, tip, CHEVRON_WIDTH, color);
    scene.stroke_line(tip, bottom, CHEVRON_WIDTH, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::Any;

    fn ft_secs(s: f64) -> FrameTime {
        FrameTime::from_nanos((s * 1_000_000_000.0) as u64)
    }

    #[derive(Default)]
    struct Recorder {
        clips: Vec<(Point, Size)>,
        lines: Vec<(Point, Point, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, _o: Point, _s: Size, _r: f64, _c: Color) {}
        fn push_clip(&mut self, origin: Point, size: Size) {
            self.clips.push((origin, size));
        }
        fn pop_clip(&mut self) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.lines.push((p0, p1, c));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
        fn draw_glyph_run(&mut self, _run: frust::authoring::scene::GlyphRun) {}
    }

    fn build<S: 'static>(view: &AccordionView<S>) -> AccordionWidget {
        let mut counter = 0u64;
        View::<S>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout(w: &mut AccordionWidget, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(
            &mut lctx,
            &BoxConstraints::new(Size::new(320.0, 0.0), Size::new(320.0, f64::INFINITY)),
        )
    }

    fn paint_at(w: &mut AccordionWidget, size: Size, theme: Option<&Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut ctx = match theme {
            Some(th) => PaintCtx::new(Point::ZERO, size).with_theme(th),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    fn body() -> frust::SizedBoxView<()> {
        frust::SizedBox::<()>(Some(200.0), Some(100.0))
    }

    #[test]
    fn closed_reports_only_header_height() {
        // Measurements compared across layouts: hold the shared locale slot so a
        // test writing the default locale cannot reshape the header in between.
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let view: AccordionView<()> = accordion("Details", body()).open(false);
        let mut w = build(&view);
        let size = layout(&mut w, None);
        assert_eq!(size.height, w.header_height);
        assert!(w.body_full_height > 0.0);
    }

    #[test]
    fn open_reports_header_plus_full_body() {
        // Measurements compared across layouts: hold the shared locale slot so a
        // test writing the default locale cannot reshape the header in between.
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let view: AccordionView<()> = accordion("Details", body()).open(true);
        let mut w = build(&view);
        let size = layout(&mut w, None);
        assert!((size.height - (w.header_height + w.body_full_height)).abs() < 1e-6);
    }

    #[test]
    fn reveal_driver_lands_between_endpoints_mid_animation() {
        // The reveal driver interpolates strictly between 0 and 1 partway
        // through a 220ms open animation.
        let mut d = RevealDriver::new(0.0);
        assert_eq!(d.value(), 0.0);
        d.set_target(1.0);
        let dur = Duration::from_millis(220);
        // A monotonic curve keeps the mid-duration read cleanly between the
        // endpoints (the Glyph spatial bezier overshoots and can reach ~1 by
        // mid-flight — the driver mechanism, not the curve, is under test here).
        let curve = Curve::Linear;
        d.advance(ft_secs(0.0), dur, curve); // seed the clock
        let still = d.advance(ft_secs(0.11), dur, curve); // half-way
        let mid = d.value();
        assert!(mid > 0.0 && mid < 1.0, "reveal mid-animation: {mid}");
        assert!(still, "still animating at the halfway point");
        // Completing the duration settles exactly on the target.
        d.advance(ft_secs(0.5), dur, curve);
        assert_eq!(d.value(), 1.0);
    }

    #[test]
    fn height_is_between_closed_and_open_at_mid_reveal() {
        // Measurements compared across layouts: hold the shared locale slot so a
        // test writing the default locale cannot reshape the header in between.
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let view: AccordionView<()> = accordion("Details", body()).open(true);
        let mut w = build(&view);
        layout(&mut w, None); // measures header + full body at reveal 1.0
        let header = w.header_height;
        let full = header + w.body_full_height;

        // Force a mid reveal and re-measure.
        w.reveal_value = 0.5;
        let size = layout(&mut w, None);
        assert!(
            size.height > header && size.height < full,
            "height {} between {} and {}",
            size.height,
            header,
            full
        );
        assert!((size.height - (header + 0.5 * w.body_full_height)).abs() < 1e-6);
    }

    #[test]
    fn chevron_rotates_toward_down_as_it_opens() {
        // Measurements compared across layouts: hold the shared locale slot so a
        // test writing the default locale cannot reshape the header in between.
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        // Closed: chevron points right (tip at max x).
        let closed: AccordionView<()> = accordion("Details", body()).open(false);
        let mut w = build(&closed);
        layout(&mut w, None);
        let hh = w.header_height;
        let rec_closed = paint_at(&mut w, Size::new(320.0, hh), None);
        let cn = rec_closed.lines.len();
        let closed_tip = rec_closed.lines[cn - 1].0; // tip point of the second arm
        // Open fully: tip rotates 90° toward pointing down (x decreases).
        let open: AccordionView<()> = accordion("Details", body()).open(true);
        let mut w2 = build(&open);
        let size2 = layout(&mut w2, None);
        let rec_open = paint_at(&mut w2, size2, None);
        let on = rec_open.lines.len();
        let open_tip = rec_open.lines[on - 1].0;
        assert!(open_tip.x < closed_tip.x);
    }

    #[test]
    fn controlled_toggle_never_self_mutates_open() {
        #[derive(Default)]
        struct S {
            toggles: u32,
        }
        let view: AccordionView<S> =
            accordion("Details", frust::SizedBox::<S>(Some(200.0), Some(80.0)))
                .open(false)
                .on_toggle(|s: &mut S| s.toggles += 1);
        let mut w = build(&view);
        layout_generic(&mut w);

        let ev = |phase, y: f64| {
            InputEvent::Pointer(frust_core::PointerEvent {
                phase,
                position: Point::new(20.0, y),
                button: frust_core::PointerButton::Primary,
            })
        };
        let mut state = S::default();
        let dispatch = |w: &mut AccordionWidget, s: &mut S, e: &InputEvent| {
            let sa: &mut dyn Any = s;
            let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(320.0, 400.0));
            w.event(&mut ctx, e)
        };
        let hy = w.header_height / 2.0;
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, hy));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, hy));
        assert_eq!(state.toggles, 1);
        // The widget's own `open` is unchanged — controlled contract.
        assert!(!w.open);
    }

    fn layout_generic(w: &mut AccordionWidget) {
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(
            &mut lctx,
            &BoxConstraints::new(Size::new(320.0, 0.0), Size::new(320.0, f64::INFINITY)),
        );
    }

    #[test]
    fn up_outside_header_does_not_toggle() {
        #[derive(Default)]
        struct S {
            toggles: u32,
        }
        let view: AccordionView<S> =
            accordion("Details", frust::SizedBox::<S>(Some(200.0), Some(80.0)))
                .open(true)
                .on_toggle(|s: &mut S| s.toggles += 1);
        let mut w = build(&view);
        layout_generic(&mut w);
        let ev = |phase, y: f64| {
            InputEvent::Pointer(frust_core::PointerEvent {
                phase,
                position: Point::new(20.0, y),
                button: frust_core::PointerButton::Primary,
            })
        };
        let mut state = S::default();
        let dispatch = |w: &mut AccordionWidget, s: &mut S, e: &InputEvent| {
            let sa: &mut dyn Any = s;
            let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(320.0, 400.0));
            w.event(&mut ctx, e)
        };
        let hy = w.header_height / 2.0;
        let below = w.header_height + 20.0;
        dispatch(&mut w, &mut state, &ev(PointerPhase::Down, hy));
        dispatch(&mut w, &mut state, &ev(PointerPhase::Up, below));
        assert_eq!(state.toggles, 0);
    }

    #[test]
    fn reduce_motion_snaps_to_target() {
        let mut theme = crate::baseline();
        theme.motion.reduce_motion = true;
        let closed: AccordionView<()> = accordion("Details", body()).open(false);
        let mut w = build(&closed);
        layout(&mut w, Some(&theme));
        let open: AccordionView<()> = accordion("Details", body()).open(true);
        let mut counter = 0u64;
        <AccordionView<()> as View<()>>::rebuild(
            &open,
            &closed,
            &mut w,
            &mut BuildCtx::new(&mut counter),
        );
        // One paint under reduce_motion snaps reveal straight to 1.0. `layout`
        // last ran against the pre-snap (closed) value, so this pass — even
        // though it never touches the spring driver — moved a layout-relevant
        // value and must still request exactly one relayout: the reduce-motion
        // snap is one of the cases the before/after comparison covers alongside
        // the driver's landing frame (the landing-frame relayout guard; see
        // docs/REVIEW_FOCUS.md's layout-skip section).
        let mut ctx =
            PaintCtx::new(Point::ZERO, Size::new(320.0, w.header_height)).with_theme(&theme);
        let mut rec = Recorder::default();
        w.paint(&mut ctx, &mut rec);
        assert_eq!(w.reveal_value, 1.0);
        assert!(
            ctx.needs_layout(),
            "the snap moved a layout-relevant value, so it must request one relayout"
        );

        // The relayout a real shell would run on seeing `needs_layout`: the
        // reported height must reach the target on the snap frame, not some
        // later one.
        let snapped_size = layout(&mut w, Some(&theme));
        assert!((snapped_size.height - (w.header_height + w.body_full_height)).abs() < 1e-9);

        // Settled: no ongoing animation frames follow the one relayout.
        let mut ctx2 = PaintCtx::new(Point::ZERO, snapped_size).with_theme(&theme);
        let mut rec2 = Recorder::default();
        w.paint(&mut ctx2, &mut rec2);
        assert!(
            !ctx2.needs_layout(),
            "a snap requests exactly one relayout, never an ongoing frame request"
        );
    }

    #[test]
    fn paint_requests_layout_while_reveal_is_animating() {
        // After `set_target` flips open (via a
        // rebuild), each paint during the reveal animation must report
        // `PaintOutcome::needs_layout == true`; once settled, false. Driven
        // through `RenderRoot` (not a bare `PaintCtx`) since only
        // `RenderRoot::paint` accepts an explicit `FrameTime` from outside
        // `frust-core`.
        let mut state = ();
        let mut root: frust_core::RenderRoot<(), AccordionView<()>> = frust_core::RenderRoot::new();
        root.rebuild(
            &mut |_s: &mut ()| accordion("Details", body()).open(false),
            &mut state,
        );
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(320.0, 400.0), &mut tcx as &mut dyn Any);
        let mut scene = Recorder::default();
        let settled_closed = root.paint(&mut scene, FrameTime::ZERO);
        assert!(
            !settled_closed.needs_layout,
            "already-settled closed state requests no layout"
        );

        // Flip open — the reveal driver now has a pending retarget.
        root.rebuild(
            &mut |_s: &mut ()| accordion("Details", body()).open(true),
            &mut state,
        );
        root.layout_with_text(Size::new(320.0, 400.0), &mut tcx as &mut dyn Any);

        let mut t_ns = 0u64;
        let mut saw_animating_frame = false;
        let mut last_size =
            root.layout_with_text(Size::new(320.0, 400.0), &mut tcx as &mut dyn Any);
        loop {
            let mut scene = Recorder::default();
            let outcome = root.paint(&mut scene, FrameTime::from_nanos(t_ns));
            if outcome.needs_layout {
                saw_animating_frame = true;
                assert!(outcome.needs_frame, "request_layout implies needs_frame");
                // Re-run layout for the next frame, as a real shell would on
                // seeing `needs_layout` in the pending change flags.
                last_size =
                    root.layout_with_text(Size::new(320.0, 400.0), &mut tcx as &mut dyn Any);
            } else {
                break;
            }
            t_ns += 16_000_000; // ~16ms per simulated frame
            assert!(
                t_ns < 2_000_000_000,
                "reveal animation should settle well under 2s of simulated frames"
            );
        }
        assert!(
            saw_animating_frame,
            "at least one paint during the reveal reported needs_layout"
        );

        // The landing-frame relayout guard: the *last* layout this
        // shell-honest loop ever runs lands exactly on the fully-open target
        // height, matching a freshly-built already-open instance (which starts
        // revealed with no animation at all, per the module docs) — never a
        // hair short of it. See docs/REVIEW_FOCUS.md's layout-skip section.
        // Shaped against the root's own text context: a context built later
        // can resolve the title's family to a different face once any test
        // in this process has registered the bundled faces, which
        // `TextContext::register_fonts` records process-wide.
        let open_ref: AccordionView<()> = accordion("Details", body()).open(true);
        let mut w_ref = build(&open_ref);
        let target = w_ref.layout(
            &mut LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
            &BoxConstraints::new(Size::new(320.0, 0.0), Size::new(320.0, f64::INFINITY)),
        );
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
    fn multi_instance_toggle_only_animates_the_toggled_instance() {
        // Three accordions in a Column — toggling
        // only the middle one must animate only its own body clip/height,
        // leaving the other two closed and clip-free throughout. Regression
        // guard for the "content on wrong instance" symptom now that
        // relayout tracks the reveal animation.
        #[derive(Default)]
        struct S {
            open: [bool; 3],
        }

        fn body_s() -> frust::SizedBoxView<S> {
            frust::SizedBox::<S>(Some(200.0), Some(100.0))
        }

        // erasure: keep test root is RenderRoot<S, AnyView<S>>, whose rebuild needs an AnyView-returning view fn
        fn view(s: &mut S) -> AnyView<S> {
            any(frust::column()
                .child(
                    accordion("A", body_s())
                        .open(s.open[0])
                        .on_toggle(|s: &mut S| s.open[0] = !s.open[0]),
                )
                .child(
                    accordion("B", body_s())
                        .open(s.open[1])
                        .on_toggle(|s: &mut S| s.open[1] = !s.open[1]),
                )
                .child(
                    accordion("C", body_s())
                        .open(s.open[2])
                        .on_toggle(|s: &mut S| s.open[2] = !s.open[2]),
                ))
        }

        let mut state = S::default();
        let mut root: frust_core::RenderRoot<S, AnyView<S>> = frust_core::RenderRoot::new();
        root.rebuild(&mut view, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(320.0, 2000.0), &mut tcx as &mut dyn Any);
        let mut scene = Recorder::default();
        root.paint(&mut scene, FrameTime::ZERO);
        assert!(scene.clips.is_empty(), "all three closed: no body clip yet");

        // Toggle only the middle instance open.
        state.open[1] = true;
        root.rebuild(&mut view, &mut state);
        root.layout_with_text(Size::new(320.0, 2000.0), &mut tcx as &mut dyn Any);

        let mut t_ns = 0u64;
        let mut saw_mid_clip = false;
        loop {
            let mut scene = Recorder::default();
            let outcome = root.paint(&mut scene, FrameTime::from_nanos(t_ns));
            // Only the toggled (middle) instance ever reveals a body clip —
            // A and C stay closed and clip-free on every frame.
            assert!(
                scene.clips.len() <= 1,
                "only the toggled instance ever reveals a body clip, got {}",
                scene.clips.len()
            );
            if let Some(&(_, size)) = scene.clips.first() {
                saw_mid_clip = true;
                assert!(size.height > 0.0);
            }
            if !outcome.needs_layout {
                break;
            }
            root.layout_with_text(Size::new(320.0, 2000.0), &mut tcx as &mut dyn Any);
            t_ns += 16_000_000;
            assert!(
                t_ns < 2_000_000_000,
                "reveal animation should settle well under 2s of simulated frames"
            );
        }
        assert!(
            saw_mid_clip,
            "the toggled instance revealed a body clip during animation"
        );
    }

    #[test]
    fn semantics_is_a_button_with_expanded_state_forwarding_body() {
        fn logic(_s: &mut ()) -> AccordionView<()> {
            accordion("Details", frust::text("body content")).open(true)
        }
        let mut root: frust_core::RenderRoot<(), AccordionView<()>> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(320.0, 400.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button)
            .expect("accordion contributes a Role::Button node");
        assert_eq!(node.label(), Some("Details"));
        assert!(!node.children().is_empty(), "the body is a semantics child");
    }

    // ---- Header slots -------------------------------------------------------

    #[derive(Default)]
    struct SlotState {
        toggles: u32,
        taps: u32,
    }

    /// A fixed-size interactive leaf firing `on_tap` on up-inside.
    struct TapView {
        size: Size,
        on_tap: Rc<dyn Fn(&mut SlotState)>,
    }
    struct TapWidget {
        size: Size,
        on_tap: frust::authoring::ErasedCallback,
        captured: bool,
    }
    impl View<SlotState> for TapView {
        type Element = TapWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> TapWidget {
            TapWidget {
                size: self.size,
                on_tap: frust::authoring::erase_callback(&self.on_tap),
                captured: false,
            }
        }
        fn rebuild(&self, _p: &Self, e: &mut TapWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            e.size = self.size;
            e.on_tap = frust::authoring::erase_callback(&self.on_tap);
            ChangeFlags::LAYOUT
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
                    if self.captured {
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

    fn tap(w: f64, h: f64) -> TapView {
        TapView {
            size: Size::new(w, h),
            on_tap: Rc::new(|s: &mut SlotState| s.taps += 1),
        }
    }

    fn slot_body() -> frust::SizedBoxView<SlotState> {
        frust::SizedBox::<SlotState>(Some(200.0), Some(40.0))
    }

    fn slotted() -> AccordionView<SlotState> {
        accordion("Details", slot_body())
            .on_toggle(|s: &mut SlotState| s.toggles += 1)
            .leading(frust::SizedBox::<SlotState>(Some(24.0), Some(24.0)))
            .count("12")
            .trailing(tap(40.0, 24.0))
    }

    fn layout_at(w: &mut AccordionWidget, width: f64) -> Size {
        layout_in(w, &mut TextContext::new(), width)
    }

    /// Lay `w` out at `width` against `tcx`, unthemed.
    ///
    /// A test comparing one widget's measurements with another's lays both
    /// out against **one** context. Registering a face is process-wide (the
    /// app-font record every `TextContext` built afterwards is seeded from),
    /// and other tests in this binary register Glyph's bundled faces at an
    /// arbitrary moment. A context built before that resolves the title's
    /// "IBM Plex Mono" stack to the system monospace face, one built after it
    /// to the bundled Plex Mono, whose line is taller, so two fresh contexts
    /// can measure the same title at two heights. One context keeps the face
    /// it was seeded with, so the comparison sees only the widget.
    fn layout_in(w: &mut AccordionWidget, tcx: &mut TextContext, width: f64) -> Size {
        let mut lctx = LayoutCtx::with_text_context(tcx as &mut dyn Any);
        w.layout(
            &mut lctx,
            &BoxConstraints::new(Size::new(width, 0.0), Size::new(width, f64::INFINITY)),
        )
    }

    fn click(w: &mut AccordionWidget, s: &mut SlotState, at: Point) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let sa: &mut dyn Any = s;
            let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(320.0, 400.0));
            w.event(
                &mut ctx,
                &InputEvent::Pointer(frust_core::PointerEvent {
                    phase,
                    position: at,
                    button: frust_core::PointerButton::Primary,
                }),
            );
        }
    }

    fn centre(origin: Point, size: Size) -> Point {
        Point::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0)
    }

    #[test]
    fn slots_lay_out_leading_title_count_trailing_chevron_in_order() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let mut w = build(&slotted());
        let size = layout_at(&mut w, 320.0);
        let leading = w.leading.as_ref().unwrap();
        let trailing = w.trailing.as_ref().unwrap();
        let chevron_left = 320.0 - HEADER_PAD_X - CHEVRON_ARM * 2.0;
        assert!(leading.origin().x >= HEADER_PAD_X);
        assert!(leading.origin().x + leading.size().width <= w.title_x);
        assert!(w.title_x + w.title_size.width <= w.count_x);
        assert!(w.count_x + w.count_size.width <= trailing.origin().x);
        assert!(trailing.origin().x + trailing.size().width <= chevron_left);
        assert!(chevron_left <= size.width);
        // Slots are vertically centred in the header.
        let mid = w.header_height / 2.0;
        let lc = leading.origin().y + leading.size().height / 2.0;
        assert!((lc - mid).abs() < 1e-6);
    }

    #[test]
    fn a_tap_in_the_trailing_slot_fires_its_handler_and_not_on_toggle() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let mut w = build(&slotted());
        layout_at(&mut w, 320.0);
        let t = w.trailing.as_ref().unwrap();
        let at = centre(t.origin(), t.size());
        let mut s = SlotState::default();
        click(&mut w, &mut s, at);
        assert_eq!((s.taps, s.toggles), (1, 0));
    }

    #[test]
    fn an_inert_trailing_slot_swallows_the_press_without_toggling() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let view: AccordionView<SlotState> = accordion("Details", slot_body())
            .on_toggle(|s: &mut SlotState| s.toggles += 1)
            .trailing(frust::SizedBox::<SlotState>(Some(40.0), Some(24.0)));
        let mut w = build(&view);
        layout_at(&mut w, 320.0);
        let t = w.trailing.as_ref().unwrap();
        let at = centre(t.origin(), t.size());
        let mut s = SlotState::default();
        click(&mut w, &mut s, at);
        assert_eq!((s.taps, s.toggles), (0, 0));
    }

    #[test]
    fn a_tap_on_the_title_the_count_or_the_leading_view_toggles() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let mut w = build(&slotted());
        layout_at(&mut w, 320.0);
        let hy = w.header_height / 2.0;
        let leading = w.leading.as_ref().unwrap();
        let spots = [
            Point::new(w.title_x + w.title_size.width / 2.0, hy),
            Point::new(w.count_x + w.count_size.width / 2.0, hy),
            centre(leading.origin(), leading.size()),
        ];
        let mut s = SlotState::default();
        for at in spots {
            click(&mut w, &mut s, at);
        }
        assert_eq!((s.toggles, s.taps), (3, 0));
    }

    #[test]
    fn a_leading_view_that_handles_the_press_does_not_toggle() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let view: AccordionView<SlotState> = accordion("Details", slot_body())
            .on_toggle(|s: &mut SlotState| s.toggles += 1)
            .leading(tap(24.0, 24.0));
        let mut w = build(&view);
        layout_at(&mut w, 320.0);
        let l = w.leading.as_ref().unwrap();
        let at = centre(l.origin(), l.size());
        let mut s = SlotState::default();
        click(&mut w, &mut s, at);
        assert_eq!((s.taps, s.toggles), (1, 0));
    }

    // ---- A captured gesture keeps its events -------------------------------

    use crate::test_support::{ProbeHits, probe};

    fn send(w: &mut AccordionWidget, s: &mut SlotState, phase: PointerPhase, at: Point) {
        let sa: &mut dyn Any = s;
        let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(320.0, 400.0));
        w.event(
            &mut ctx,
            &InputEvent::Pointer(frust_core::PointerEvent {
                phase,
                position: at,
                button: frust_core::PointerButton::Primary,
            }),
        );
    }

    /// An open accordion whose body is a column of two 200x30 probes, with an
    /// interactive trailing slot and `leading` in the leading slot.
    fn captor_rig(
        first: &Rc<ProbeHits>,
        second: &Rc<ProbeHits>,
        leading: &Rc<ProbeHits>,
    ) -> AccordionWidget {
        let body = frust::column()
            .child(probe(200.0, 30.0, first))
            .child(probe(200.0, 30.0, second));
        let view: AccordionView<SlotState> = accordion("Details", body)
            .open(true)
            .on_toggle(|s: &mut SlotState| s.toggles += 1)
            .leading(probe(24.0, 24.0, leading))
            .trailing(tap(40.0, 24.0));
        let mut w = build(&view);
        layout_at(&mut w, 320.0);
        w
    }

    /// The centres of the first and second body probes, and of the trailing slot.
    fn captor_points(w: &AccordionWidget) -> (Point, Point, Point) {
        let body = w.body.origin();
        let t = w.trailing.as_ref().unwrap();
        (
            Point::new(body.x + 10.0, body.y + 15.0),
            Point::new(body.x + 10.0, body.y + 45.0),
            centre(t.origin(), t.size()),
        )
    }

    #[test]
    fn a_body_press_released_inside_the_trailing_slot_ends_at_the_body_captor() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let (first, second, lead) = (Rc::default(), Rc::default(), Rc::default());
        let mut w = captor_rig(&first, &second, &lead);
        let (on_first, on_second, on_trailing) = captor_points(&w);
        let mut s = SlotState::default();

        send(&mut w, &mut s, PointerPhase::Down, on_first);
        assert_eq!(first.downs.get(), 1, "precondition: the press hit the body");
        send(&mut w, &mut s, PointerPhase::Move, on_trailing);
        send(&mut w, &mut s, PointerPhase::Up, on_trailing);
        assert_eq!(first.taps.get(), 1, "the body captor saw the Up");
        assert!(!w.body.is_active(), "the body's capture ended with the Up");
        assert_eq!(s.taps, 0, "the trailing slot saw none of it");

        // The next tap on a different body child reaches that child.
        send(&mut w, &mut s, PointerPhase::Down, on_second);
        send(&mut w, &mut s, PointerPhase::Up, on_second);
        assert_eq!((second.downs.get(), second.taps.get()), (1, 1));
        assert_eq!(first.downs.get(), 1, "the first child took no second press");
        assert_eq!(s.toggles, 0);
    }

    #[test]
    fn a_leading_press_released_inside_the_trailing_slot_ends_at_the_leading_captor() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let (first, second, lead) = (Rc::default(), Rc::default(), Rc::default());
        let mut w = captor_rig(&first, &second, &lead);
        let (_, _, on_trailing) = captor_points(&w);
        let l = w.leading.as_ref().unwrap();
        let on_leading = centre(l.origin(), l.size());
        let mut s = SlotState::default();

        send(&mut w, &mut s, PointerPhase::Down, on_leading);
        assert_eq!(
            lead.downs.get(),
            1,
            "precondition: the press hit the leading"
        );
        send(&mut w, &mut s, PointerPhase::Up, on_trailing);
        assert_eq!(lead.taps.get(), 1, "the leading captor saw the Up");
        assert!(!w.leading.as_ref().unwrap().is_active());
        assert_eq!((s.taps, s.toggles), (0, 0));

        // The next tap on the trailing slot is the trailing slot's.
        send(&mut w, &mut s, PointerPhase::Down, on_trailing);
        send(&mut w, &mut s, PointerPhase::Up, on_trailing);
        assert_eq!((s.taps, s.toggles), (1, 0));
        assert_eq!(lead.downs.get(), 1);
    }

    #[test]
    fn a_cancel_inside_the_trailing_slot_reaches_the_body_captor() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let (first, second, lead) = (Rc::default(), Rc::default(), Rc::default());
        let mut w = captor_rig(&first, &second, &lead);
        let (on_first, on_second, on_trailing) = captor_points(&w);
        let mut s = SlotState::default();

        send(&mut w, &mut s, PointerPhase::Down, on_first);
        send(&mut w, &mut s, PointerPhase::Cancel, on_trailing);
        assert!(!w.body.is_active(), "the Cancel ended the body's capture");
        // The captor was cancelled, so a stray Up completes no tap.
        send(&mut w, &mut s, PointerPhase::Up, on_first);
        assert_eq!(first.taps.get(), 0, "the Cancel reached the captor");

        send(&mut w, &mut s, PointerPhase::Down, on_second);
        send(&mut w, &mut s, PointerPhase::Up, on_second);
        assert_eq!((second.downs.get(), second.taps.get()), (1, 1));
        assert_eq!(s.taps, 0);
    }

    #[test]
    fn a_slotless_accordion_keeps_its_exact_header_geometry() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let view: AccordionView<()> = accordion("Details", body());
        let mut w = build(&view);
        let size = layout(&mut w, None);
        assert_eq!(size.width, 320.0);
        assert_eq!(size.height, w.title_size.height + HEADER_PAD_Y * 2.0);
        assert_eq!(w.title_x, HEADER_PAD_X);
        assert!(w.leading.is_none() && w.trailing.is_none() && w.count.is_none());
    }

    #[test]
    fn the_header_grows_for_a_taller_slot_and_never_shrinks() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        // One text context for all three: see `layout_in`.
        let mut tcx = TextContext::new();
        let plain: AccordionView<SlotState> = accordion("Details", slot_body());
        let mut p = build(&plain);
        layout_in(&mut p, &mut tcx, 320.0);
        let base = p.header_height;

        let short: AccordionView<SlotState> = accordion("Details", slot_body())
            .trailing(frust::SizedBox::<SlotState>(Some(20.0), Some(4.0)));
        let mut s = build(&short);
        layout_in(&mut s, &mut tcx, 320.0);
        assert_eq!(
            s.header_height, base,
            "a short slot never shrinks the header"
        );

        let tall: AccordionView<SlotState> = accordion("Details", slot_body())
            .leading(frust::SizedBox::<SlotState>(Some(20.0), Some(80.0)));
        let mut t = build(&tall);
        layout_in(&mut t, &mut tcx, 320.0);
        assert!(t.header_height >= 80.0 && t.header_height > base);
    }

    /// The slotless accordion and its variants with header pieces no taller
    /// than the title line, all titled "Details".
    fn fitting_title_variants() -> Vec<(&'static str, AccordionView<SlotState>)> {
        let title = || accordion("Details", slot_body());
        let small = || frust::SizedBox::<SlotState>(Some(20.0), Some(4.0));
        vec![
            ("leading", title().leading(small())),
            ("count", title().count("12")),
            ("trailing", title().trailing(small())),
            (
                "all three",
                title().leading(small()).count("12").trailing(small()),
            ),
        ]
    }

    /// Asserts every [`fitting_title_variants`] entry measures its title and
    /// header exactly as the slotless accordion does, laid out against `tcx`.
    fn assert_fitting_title_matches_slotless(tcx: &mut TextContext) {
        let mut plain = build(&accordion("Details", slot_body()));
        layout_in(&mut plain, tcx, 320.0);
        assert!(!plain.title.single_line, "precondition: the plain path");
        for (name, view) in fitting_title_variants() {
            let mut w = build(&view);
            layout_in(&mut w, tcx, 320.0);
            assert!(w.title.single_line, "{name}: the one-line ellipsis path");
            assert_eq!(w.title_size.height, plain.title_size.height, "{name}");
            assert_eq!(w.title_size.width, plain.title_size.width, "{name}");
            assert_eq!(w.header_height, plain.header_height, "{name}");
        }
    }

    #[test]
    fn a_fitting_title_measures_the_same_with_and_without_a_slot() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        assert_fitting_title_matches_slotless(&mut TextContext::new());
    }

    /// The interleaving that made the slot test fail: the bundled faces are
    /// registered process-wide between the slotless layout and the slotted
    /// one. A context built before the registration keeps its face, so the
    /// two still measure alike, and a context built after it (the bundled
    /// Plex Mono face) measures alike too.
    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn a_registration_between_the_layouts_leaves_a_shared_context_alike() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let mut early = TextContext::new();
        let mut plain = build(&accordion("Details", slot_body()));
        layout_in(&mut plain, &mut early, 320.0);
        // Registers every bundled Glyph face process-wide.
        let mut late = crate::badge::typeface_probe::text_context();
        let mut short = build(
            &accordion("Details", slot_body())
                .trailing(frust::SizedBox::<SlotState>(Some(20.0), Some(4.0))),
        );
        layout_in(&mut short, &mut early, 320.0);
        assert_eq!(short.header_height, plain.header_height);
        assert_fitting_title_matches_slotless(&mut late);
    }

    #[test]
    fn a_long_title_ellipsizes_on_one_line_before_the_trailing_slot() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        // One text context for both: see `layout_in`.
        let mut tcx = TextContext::new();
        let mut short = build(&slotted());
        layout_in(&mut short, &mut tcx, 320.0);
        let long_title = "An extremely long accordion title that cannot possibly fit in one line";
        let view: AccordionView<SlotState> = accordion(long_title, slot_body())
            .leading(frust::SizedBox::<SlotState>(Some(24.0), Some(24.0)))
            .count("12")
            .trailing(tap(40.0, 24.0));
        let mut w = build(&view);
        layout_in(&mut w, &mut tcx, 320.0);
        let trailing_x = w.trailing.as_ref().unwrap().origin().x;
        assert!(w.title_x + w.title_size.width <= w.count_x);
        assert!(w.count_x + w.count_size.width <= trailing_x);
        assert_eq!(
            w.title_size.height, short.title_size.height,
            "the title stays on one line"
        );
    }

    #[test]
    fn rebuild_swaps_a_slots_view_and_removes_it() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let first = slotted();
        let mut w = build(&first);
        layout_at(&mut w, 320.0);
        assert_eq!(w.trailing.as_ref().unwrap().size(), Size::new(40.0, 24.0));

        // A different view type in the slot is swapped in place.
        let second: AccordionView<SlotState> = accordion("Details", slot_body())
            .on_toggle(|s: &mut SlotState| s.toggles += 1)
            .leading(frust::SizedBox::<SlotState>(Some(24.0), Some(24.0)))
            .count("12")
            .trailing(frust::SizedBox::<SlotState>(Some(60.0), Some(30.0)));
        let mut counter = 0u64;
        <AccordionView<SlotState> as View<SlotState>>::rebuild(
            &second,
            &first,
            &mut w,
            &mut BuildCtx::new(&mut counter),
        );
        layout_at(&mut w, 320.0);
        assert_eq!(w.trailing.as_ref().unwrap().size(), Size::new(60.0, 30.0));

        // Removing the slot and the count returns the header to its plain shape.
        let third: AccordionView<SlotState> =
            accordion("Details", slot_body()).on_toggle(|s: &mut SlotState| s.toggles += 1);
        <AccordionView<SlotState> as View<SlotState>>::rebuild(
            &third,
            &second,
            &mut w,
            &mut BuildCtx::new(&mut counter),
        );
        layout_at(&mut w, 320.0);
        assert!(w.leading.is_none() && w.trailing.is_none() && w.count.is_none());
        assert_eq!(w.title_x, HEADER_PAD_X);
    }

    #[test]
    fn semantics_labels_the_button_with_the_count_and_orders_the_slots() {
        fn logic(_s: &mut ()) -> AccordionView<()> {
            accordion("Details", frust::text("body content"))
                .count("12")
                .leading(frust::text("lead-slot"))
                .trailing(frust::text("trail-slot"))
        }
        let mut root: frust_core::RenderRoot<(), AccordionView<()>> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(320.0, 400.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let lead = update
            .nodes
            .iter()
            .position(|(_, n)| n.value() == Some("lead-slot"))
            .expect("leading node");
        let header = update
            .nodes
            .iter()
            .position(|(_, n)| n.role() == Role::Button)
            .expect("header node");
        let trail = update
            .nodes
            .iter()
            .position(|(_, n)| n.value() == Some("trail-slot"))
            .expect("trailing node");
        assert_eq!(update.nodes[header].1.label(), Some("Details 12"));
        assert!(
            lead < header && header < trail,
            "order: {lead} {header} {trail}"
        );
    }

    // ---- Rework: slotless geometry, theming, keyboard ----------------------

    const LONG: &str = "An extremely long accordion title that cannot possibly fit in one line";

    #[test]
    fn a_slotless_long_title_keeps_its_unbounded_wrapping_layout() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        // One text context for both: see `layout_in`.
        let mut tcx = TextContext::new();
        let view: AccordionView<()> = accordion(LONG, body());
        let mut w = build(&view);
        layout_in(&mut w, &mut tcx, 320.0);
        // Pre-card behaviour: the title wraps in the width left by the
        // chevron, so it is taller than one line and the header follows it.
        let one_line: AccordionView<()> = accordion("Details", body());
        let mut o = build(&one_line);
        layout_in(&mut o, &mut tcx, 320.0);
        assert!(w.title_size.height > o.title_size.height);
        assert_eq!(w.header_height, w.title_size.height + HEADER_PAD_Y * 2.0);
        assert!(!w.title.single_line);
    }

    #[test]
    fn a_slotted_long_title_ellipsizes_on_one_line() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        // One text context for both: see `layout_in`.
        let mut tcx = TextContext::new();
        let view: AccordionView<()> = accordion(LONG, body()).count("3");
        let mut w = build(&view);
        layout_in(&mut w, &mut tcx, 320.0);
        let one_line: AccordionView<()> = accordion("Details", body());
        let mut o = build(&one_line);
        layout_in(&mut o, &mut tcx, 320.0);
        assert!(w.title.single_line);
        assert_eq!(w.title_size.height, o.title_size.height);
    }

    #[test]
    fn a_slotless_header_has_the_literal_size() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let view: AccordionView<()> = accordion("Details", body());
        let mut w = build(&view);
        let size = layout(&mut w, None);
        // Closed, 320 wide: the width is the constraint max (320). The height
        // is one title line plus HEADER_PAD_Y (14) above and below, so
        // line + 14 + 14 = line + 28; the line itself is pinned to a band.
        assert_eq!(size.width, 320.0);
        assert_eq!(HEADER_PAD_Y, 14.0);
        assert_eq!(size.height, w.title_size.height + 28.0);
        assert!(w.title_size.height > 13.0 && w.title_size.height < 25.0);
        assert_eq!(w.title_x, 16.0);
    }

    #[test]
    fn the_count_label_paints_in_the_muted_colour_of_a_non_baseline_theme() {
        let _slot = frust_widgets::test_support::LocaleSlotGuard::hold();
        let theme = crate::baseline();
        let muted = theme.scheme().on_surface_variant;
        let title = theme.scheme().on_surface;
        assert_ne!(muted, title);
        let view: AccordionView<()> = accordion("", body()).count("12");
        let mut w = build(&view);
        let size = layout(&mut w, Some(&theme));
        let mut ctx = PaintCtx::new(Point::ZERO, size).with_theme(&theme);
        let mut rec = RunRecorder::default();
        w.paint(&mut ctx, &mut rec);
        assert!(!rec.brushes.is_empty(), "the count paints a glyph run");
        assert!(
            rec.brushes.iter().all(|b| *b == Brush::Solid(muted)),
            "count run uses the theme's muted colour"
        );
    }

    #[derive(Default)]
    struct RunRecorder {
        brushes: Vec<Brush>,
    }
    impl PaintScene for RunRecorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, _o: Point, _s: Size, _r: f64, _c: Color) {}
        fn push_clip(&mut self, _o: Point, _s: Size) {}
        fn pop_clip(&mut self) {}
        fn stroke_line(&mut self, _a: Point, _b: Point, _w: f64, _c: Color) {}
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            self.brushes.push(run.brush);
        }
    }

    // ---- Typeface: the title's family follows its type-scale role ---------

    /// A closed accordion: its body is not revealed, so the only painted run
    /// is the widget's own title.
    #[cfg(feature = "bundled-fonts")]
    fn closed(_: &mut ()) -> AccordionView<()> {
        accordion("Details", frust::text("body content"))
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_title_paints_in_its_role_face_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(closed, crate::baseline(), Size::new(320.0, 400.0));
        assert_eq!(faces, [Face::PlexMono]);
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn the_title_follows_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(closed, Size::new(320.0, 400.0));
        assert_eq!(before, [Face::PlexMono]);
        assert_eq!(after, [Face::SpaceMono]);
    }
}
