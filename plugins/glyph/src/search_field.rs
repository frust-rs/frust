//! [`glyph_search_field`]/[`GlyphSearchFieldView`]: a Glyph single-line field
//! for search and filter boxes, laid out left to right as leading | input |
//! clear | trailing inside one bordered, rounded box this component draws.
//!
//! The input is the framework's controlled [`frust::text_input`], made
//! chromeless; the box paints the theme's input surface, a 1px outline and,
//! while the input holds focus, an accent ring. The leading slot defaults to
//! a painted search glyph; the clear button shows while
//! [`GlyphSearchFieldView::clearable`] is on and the value is non-empty.
//!
//! Focus: the ring reads the paint pass's focus path (`PaintCtx::has_focus`
//! ANDed with the input pod's live link), so it needs no app state, no
//! `FocusHandle` and no widget-local flag fed by callbacks, and it follows a
//! focus change on the first paint after it. A press on the box that no slot
//! child takes is forwarded to the input, clamped into its bounds, so it
//! focuses the input. Pressing the clear button, or a slot child, while the
//! input holds focus keeps that focus.
//!
//! Text: the typed text and placeholder take the theme's monospace family, the
//! theme's ink and `text_input`'s default size. [`GlyphSearchFieldView::text_size`]
//! sets only the size, for a dense layout; the ink and family keep resolving
//! from the theme, and the size follows the user's text scale as the default
//! does.

use std::rc::Rc;

use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, CursorIcon,
    ErasedArgCallback, EventCtx, EventResult, InputEvent, KeyEvent, LayoutCtx, PaintCtx,
    PaintScene, PointerEvent, PointerPhase, Role, SemanticsCtx, View, Widget, build_child,
    erase_callback_arg, rebuild_child, route_event_single, teardown_child,
};
use frust::{FocusHandle, KeyEventResult, TextInputView, Theme, text_input};
use kurbo::{Circle, Point, Rect, RoundedRect, Shape, Size};
use peniko::{Brush, Color};

use crate::press::presses;
use crate::slot::reconcile_view_slot;

/// Default box height, in logical px.
const DEFAULT_HEIGHT: f64 = 34.0;
/// Default corner radius, in logical px.
const DEFAULT_RADIUS: f64 = 8.0;
/// Horizontal padding inside the box.
const PAD_X: f64 = 10.0;
/// Gap between neighbouring parts.
const GAP: f64 = 8.0;
/// The idle outline's width.
const BORDER_WIDTH: f64 = 1.0;
/// The focus ring's width.
const RING_WIDTH: f64 = 1.5;
/// Edge of the square the search glyph is drawn in.
const GLYPH_BOX: f64 = 14.0;
/// Edge of the square the clear mark is drawn in.
const CLEAR_BOX: f64 = 14.0;
/// Stroke width of the search glyph and the clear mark.
const MARK_STROKE: f64 = 1.5;
/// Width taken under an unbounded constraint.
const INTRINSIC_WIDTH: f64 = 240.0;
/// Alpha applied to the outline and marks of a disabled field.
const DISABLED_ALPHA: f32 = 0.38;
/// Accessible name of the clear button.
const CLEAR_LABEL: &str = "Clear";
/// Flattening tolerance for the outline and glyph paths.
const PATH_TOLERANCE: f64 = 0.1;

/// Unthemed-fallback input surface (Glyph dark `bg-surface` `#161a23`).
const SURFACE: Color = Color::from_rgb8(0x16, 0x1a, 0x23);
/// Unthemed-fallback outline (Glyph dark `border-bright`, flattened).
const OUTLINE: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);
/// Unthemed-fallback focus ring (Glyph dark accent `#ffb627`).
const RING: Color = Color::from_rgb8(0xff, 0xb6, 0x27);
/// Unthemed-fallback mark ink (Glyph dark `fg-muted` `#a39c88`).
const MUTED_INK: Color = Color::from_rgb8(0xa3, 0x9c, 0x88);
/// Unthemed-fallback pressed mark ink (Glyph dark `fg` `#f2ead9`).
const INK: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);

/// A view-held, typed text callback (erased on build).
type OnText<State> = Rc<dyn Fn(&mut State, String)>;
/// A view-held key hook, forwarded to the inner input.
type OnKey<State> = Rc<dyn Fn(&mut State, &KeyEvent) -> KeyEventResult>;

/// What the leading slot holds.
enum Leading<State: 'static> {
    /// The painted search glyph (the default).
    Glyph,
    /// A caller view.
    View(AnyView<State>),
    /// Nothing.
    None,
}

/// A declarative Glyph search field. See the [module docs](self).
pub struct GlyphSearchFieldView<State: 'static> {
    value: String,
    on_change: OnText<State>,
    placeholder: String,
    on_submit: Option<OnText<State>>,
    on_key: Option<OnKey<State>>,
    leading: Leading<State>,
    trailing: Option<AnyView<State>>,
    clearable: bool,
    autofocus: bool,
    focus_handle: Option<FocusHandle>,
    enabled: bool,
    height: f64,
    corner_radius: f64,
    text_size: Option<f32>,
    semantics_label: Option<String>,
}

/// Create a Glyph search field showing `value` that fires
/// `on_change(state, text)` on every edit. Controlled: the app stores the text
/// and passes it back on the next build.
pub fn glyph_search_field<State: 'static>(
    value: impl Into<String>,
    on_change: impl Fn(&mut State, String) + 'static,
) -> GlyphSearchFieldView<State> {
    GlyphSearchFieldView {
        value: value.into(),
        on_change: Rc::new(on_change),
        placeholder: String::new(),
        on_submit: None,
        on_key: None,
        leading: Leading::Glyph,
        trailing: None,
        clearable: false,
        autofocus: false,
        focus_handle: None,
        enabled: true,
        height: DEFAULT_HEIGHT,
        corner_radius: DEFAULT_RADIUS,
        text_size: None,
        semantics_label: None,
    }
}

impl<State: 'static> GlyphSearchFieldView<State> {
    /// Show `placeholder` while the value is empty; it also names the field
    /// for assistive tech unless [`semantics_label`](Self::semantics_label)
    /// is set.
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Run `on_submit(state, text)` on Enter. Focus is kept.
    pub fn on_submit(mut self, on_submit: impl Fn(&mut State, String) + 'static) -> Self {
        self.on_submit = Some(Rc::new(on_submit));
        self
    }

    /// See each key the focused input receives before it handles it, as
    /// `text_input`'s `on_key` does: return `Handled` to consume a key (Escape,
    /// ArrowUp/ArrowDown for a result list), `Ignored` to leave it to the input.
    pub fn on_key(
        mut self,
        on_key: impl Fn(&mut State, &KeyEvent) -> KeyEventResult + 'static,
    ) -> Self {
        self.on_key = Some(Rc::new(on_key));
        self
    }

    /// Put `view` in the leading slot instead of the search glyph.
    pub fn leading(mut self, view: impl View<State>) -> Self {
        self.leading = Leading::View(AnyView::new(view));
        self
    }

    /// Leave the leading slot empty (no search glyph).
    pub fn no_leading(mut self) -> Self {
        self.leading = Leading::None;
        self
    }

    /// Put `view` (a key cap, a button) in the trailing slot, at the right
    /// edge, after the clear button.
    pub fn trailing(mut self, view: impl View<State>) -> Self {
        self.trailing = Some(AnyView::new(view));
        self
    }

    /// Show a clear button while the value is non-empty (default `false`).
    /// Pressing it calls `on_change` with an empty string and keeps focus.
    pub fn clearable(mut self, clearable: bool) -> Self {
        self.clearable = clearable;
        self
    }

    /// Focus the input once, on its first paint after it mounts.
    pub fn autofocus(mut self, autofocus: bool) -> Self {
        self.autofocus = autofocus;
        self
    }

    /// Take, release and observe the input's focus from app code.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Whether the field accepts input (default `true`). A disabled field
    /// refuses focus, dims its outline and marks, and shows no clear button.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The size of the typed text and placeholder, in logical px. Only the
    /// size changes: the ink and the monospace family keep resolving from the
    /// theme, and the size follows the text scale as the default does. Unset
    /// keeps `text_input`'s default size. The box height does not shrink below
    /// [`height`](Self::height).
    pub fn text_size(mut self, size: f32) -> Self {
        self.text_size = Some(size);
        self
    }

    /// The box height, in logical px (default 34). The box grows if the text
    /// or a slot view is taller.
    pub fn height(mut self, height: f64) -> Self {
        self.height = height;
        self
    }

    /// The box corner radius, in logical px (default 8), clamped to half the
    /// shorter side.
    pub fn corner_radius(mut self, radius: f64) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Name the field for assistive tech instead of the placeholder.
    pub fn semantics_label(mut self, label: impl Into<String>) -> Self {
        self.semantics_label = Some(label.into());
        self
    }

    fn leading_view(&self) -> Option<&AnyView<State>> {
        match &self.leading {
            Leading::View(v) => Some(v),
            Leading::Glyph | Leading::None => None,
        }
    }

    /// The inner input. Called for build, rebuild and teardown alike.
    fn input_view(&self) -> TextInputView<State> {
        let on_change = self.on_change.clone();
        let mut field = text_input(self.value.clone(), move |s: &mut State, t: String| {
            on_change(s, t)
        })
        .placeholder(self.placeholder.clone())
        .chromeless()
        .border_width(0.0)
        .padding(0.0, 0.0)
        .themed_mono_family()
        .enabled(self.enabled)
        .autofocus(self.autofocus);
        if let Some(size) = self.text_size {
            field = field.text_size(size);
        }
        if let Some(label) = &self.semantics_label {
            field = field.label(label.clone());
        }
        if let Some(f) = self.on_submit.clone() {
            field = field.on_submit(move |s: &mut State, t: String| f(s, t));
        }
        if let Some(f) = self.on_key.clone() {
            field = field.on_key(move |s: &mut State, k: &KeyEvent| f(s, k));
        }
        if let Some(handle) = self.focus_handle.clone() {
            field = field.focus_handle(handle);
        }
        field
    }
}

/// The retained widget for a [`GlyphSearchFieldView`].
pub struct GlyphSearchFieldWidget {
    leading: Option<ChildPod>,
    input: ChildPod,
    trailing: Option<ChildPod>,
    search_glyph: bool,
    clearable: bool,
    has_value: bool,
    enabled: bool,
    height: f64,
    corner_radius: f64,
    on_change: ErasedArgCallback<String>,
    /// Whether the clear mark shows pressed (armed, pointer still on it).
    clear_pressed: bool,
    /// Whether the clear button holds the active gesture.
    clear_captured: bool,
    /// Whether the input held focus at the last paint (gates `keep_focus`).
    focused: bool,
    /// Geometry from the last layout, in local coordinates.
    size: Size,
    glyph_rect: Option<Rect>,
    clear_rect: Option<Rect>,
}

impl<State: 'static> View<State> for GlyphSearchFieldView<State> {
    type Element = GlyphSearchFieldWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphSearchFieldWidget {
        GlyphSearchFieldWidget {
            leading: self.leading_view().map(|v| build_child(v, ctx)),
            input: build_child(&self.input_view(), ctx),
            trailing: self.trailing.as_ref().map(|v| build_child(v, ctx)),
            search_glyph: matches!(self.leading, Leading::Glyph),
            clearable: self.clearable,
            has_value: !self.value.is_empty(),
            enabled: self.enabled,
            height: self.height,
            corner_radius: self.corner_radius,
            on_change: erase_callback_arg(&self.on_change),
            clear_pressed: false,
            clear_captured: false,
            focused: false,
            size: Size::ZERO,
            glyph_rect: None,
            clear_rect: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphSearchFieldWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = reconcile_view_slot(
            prev.leading_view(),
            self.leading_view(),
            &mut element.leading,
            ctx,
        );
        flags |= rebuild_child(
            &prev.input_view(),
            &self.input_view(),
            &mut element.input,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.trailing.as_ref(),
            self.trailing.as_ref(),
            &mut element.trailing,
            ctx,
        );
        let search_glyph = matches!(self.leading, Leading::Glyph);
        let has_value = !self.value.is_empty();
        if element.search_glyph != search_glyph
            || element.clearable != self.clearable
            || element.has_value != has_value
            || element.enabled != self.enabled
            || element.height != self.height
            || element.corner_radius != self.corner_radius
        {
            element.search_glyph = search_glyph;
            element.clearable = self.clearable;
            element.has_value = has_value;
            element.enabled = self.enabled;
            element.height = self.height;
            element.corner_radius = self.corner_radius;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        // A clear button that went away mid-press drops the press with it.
        if !element.shows_clear() && element.clear_captured {
            element.clear_captured = false;
            element.clear_pressed = false;
            flags |= ChangeFlags::PAINT;
        }
        element.on_change = erase_callback_arg(&self.on_change);
        flags
    }

    fn teardown(&self, element: &mut GlyphSearchFieldWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(v), Some(p)) = (self.leading_view(), element.leading.as_mut()) {
            teardown_child(v, p, ctx);
        }
        teardown_child(&self.input_view(), &mut element.input, ctx);
        if let (Some(v), Some(p)) = (&self.trailing, element.trailing.as_mut()) {
            teardown_child(v, p, ctx);
        }
    }
}

/// The resolved inks for one paint pass.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Colors {
    surface: Color,
    outline: Color,
    ring: Color,
    mark: Color,
    mark_pressed: Color,
}

/// Resolve every ink from the theme, or the unthemed fallbacks; a disabled
/// field dims its outline and marks (its surface stays).
fn resolve_colors(theme: Option<&Theme>, enabled: bool) -> Colors {
    let colors = match theme {
        Some(t) => {
            let s = t.scheme();
            Colors {
                surface: s.surface,
                outline: s.outline,
                ring: s.primary,
                mark: s.on_surface_variant,
                mark_pressed: s.on_surface,
            }
        }
        None => Colors {
            surface: SURFACE,
            outline: OUTLINE,
            ring: RING,
            mark: MUTED_INK,
            mark_pressed: INK,
        },
    };
    if enabled {
        colors
    } else {
        Colors {
            outline: colors.outline.multiply_alpha(DISABLED_ALPHA),
            mark: colors.mark.multiply_alpha(DISABLED_ALPHA),
            mark_pressed: colors.mark_pressed.multiply_alpha(DISABLED_ALPHA),
            ..colors
        }
    }
}

/// A container-style radius: NaN or negative paints square, anything above
/// half the shorter side paints half the shorter side.
fn clamp_radius(radius: f64, size: Size) -> f64 {
    let max = size.width.min(size.height) / 2.0;
    if radius.is_nan() {
        0.0
    } else {
        radius.clamp(0.0, max.max(0.0))
    }
}

/// Stroke the rounded rect of `size` with `width`, inset so the stroke stays
/// inside the box.
fn stroke_box(
    scene: &mut dyn PaintScene,
    origin: Point,
    size: Size,
    radius: f64,
    width: f64,
    color: Color,
) {
    let half = width / 2.0;
    let rr = RoundedRect::new(
        half,
        half,
        size.width - half,
        size.height - half,
        (radius - half).max(0.0),
    );
    scene.stroke_path(
        origin,
        &rr.to_path(PATH_TOLERANCE),
        width,
        &Brush::Solid(color),
    );
}

impl GlyphSearchFieldWidget {
    fn shows_clear(&self) -> bool {
        self.clearable && self.has_value && self.enabled
    }

    /// The clear button's press target: its mark widened by half a gap each
    /// side, the full box height.
    fn clear_hit(&self) -> Option<Rect> {
        self.clear_rect
            .map(|r| Rect::new(r.x0 - GAP / 2.0, 0.0, r.x1 + GAP / 2.0, self.size.height))
    }

    fn on_clear(&self, pos: Point) -> bool {
        self.clear_hit().is_some_and(|r| r.contains(pos))
    }

    fn in_slot(&self, pos: Point) -> bool {
        [self.leading.as_ref(), self.trailing.as_ref()]
            .into_iter()
            .flatten()
            .any(|p| p.contains(pos))
    }

    fn in_box(&self, pos: Point) -> bool {
        Rect::from_origin_size(Point::ORIGIN, self.size).contains(pos)
    }

    /// `pos` clamped into the input pod's bounds, so a press beside the input
    /// reaches it.
    fn input_point(&self, pos: Point) -> Point {
        let o = self.input.origin();
        let s = self.input.size();
        let x1 = (o.x + s.width - 0.5).max(o.x);
        let y1 = (o.y + s.height - 0.5).max(o.y);
        Point::new(pos.x.clamp(o.x, x1), pos.y.clamp(o.y, y1))
    }

    /// Offer `event` to the slots (trailing, then leading), then the input;
    /// the first `Handled` wins.
    fn route_by_position(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        for pod in [self.trailing.as_mut(), self.leading.as_mut()]
            .into_iter()
            .flatten()
        {
            if route_event_single(pod, ctx, event) == EventResult::Handled {
                return EventResult::Handled;
            }
        }
        route_event_single(&mut self.input, ctx, event)
    }

    fn clear_gesture(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        match p.phase {
            PointerPhase::Down => {}
            PointerPhase::Move => {
                let inside = self.on_clear(p.position);
                if inside != self.clear_pressed {
                    self.clear_pressed = inside;
                    ctx.request_redraw();
                }
            }
            PointerPhase::Up => {
                let fire = self.on_clear(p.position) && self.shows_clear();
                self.clear_captured = false;
                self.clear_pressed = false;
                if fire {
                    (self.on_change)(ctx, String::new());
                }
                ctx.request_redraw();
            }
            PointerPhase::Cancel => {
                self.clear_captured = false;
                self.clear_pressed = false;
                ctx.request_redraw();
            }
        }
        EventResult::Handled
    }

    fn pointer(&mut self, ctx: &mut EventCtx, event: &InputEvent, p: &PointerEvent) -> EventResult {
        if self.clear_captured {
            return self.clear_gesture(ctx, p);
        }
        // A captured slot or input gesture stays with its captor.
        if let Some(pod) = [
            self.trailing.as_mut(),
            self.leading.as_mut(),
            Some(&mut self.input),
        ]
        .into_iter()
        .flatten()
        .find(|pod| pod.is_active())
        {
            return route_event_single(pod, ctx, event);
        }
        if p.phase != PointerPhase::Down {
            let result = self.route_by_position(ctx, event);
            if p.phase == PointerPhase::Move && self.in_box(p.position) {
                self.request_cursor(ctx, p.position);
            }
            return result;
        }
        if self.focused && self.in_slot(p.position) {
            ctx.keep_focus();
        }
        for pod in [self.trailing.as_mut(), self.leading.as_mut()]
            .into_iter()
            .flatten()
        {
            if route_event_single(pod, ctx, event) == EventResult::Handled {
                return EventResult::Handled;
            }
        }
        if self.shows_clear() && self.on_clear(p.position) && presses(p) {
            if self.focused {
                ctx.keep_focus();
            }
            self.clear_captured = true;
            self.clear_pressed = true;
            ctx.capture_pointer();
            ctx.request_redraw();
            return EventResult::Handled;
        }
        if !self.in_box(p.position) {
            return EventResult::Ignored;
        }
        let at = self.input_point(p.position);
        let forwarded = InputEvent::Pointer(PointerEvent { position: at, ..*p });
        route_event_single(&mut self.input, ctx, &forwarded)
    }

    /// The pointer shape over the box: a hand on the clear button, the I-beam
    /// elsewhere outside the slots, `NotAllowed` when disabled.
    fn request_cursor(&self, ctx: &mut EventCtx, pos: Point) {
        if self.in_slot(pos) {
            return;
        }
        let icon = if !self.enabled {
            CursorIcon::NotAllowed
        } else if self.shows_clear() && self.on_clear(pos) {
            CursorIcon::Pointer
        } else {
            CursorIcon::Text
        };
        ctx.set_cursor(icon);
    }

    fn paint_search_glyph(&self, scene: &mut dyn PaintScene, origin: Point, ink: Color) {
        let Some(r) = self.glyph_rect else {
            return;
        };
        let lens_r = GLYPH_BOX * 0.3;
        let centre = Point::new(r.x0 + GLYPH_BOX * 0.42, r.y0 + GLYPH_BOX * 0.42);
        let lens = Circle::new(centre, lens_r).to_path(PATH_TOLERANCE);
        scene.stroke_path(origin, &lens, MARK_STROKE, &Brush::Solid(ink));
        let edge = lens_r * std::f64::consts::FRAC_1_SQRT_2;
        let from = Point::new(centre.x + edge, centre.y + edge);
        let to = Point::new(r.x1 - MARK_STROKE / 2.0, r.y1 - MARK_STROKE / 2.0);
        scene.stroke_line(
            origin + from.to_vec2(),
            origin + to.to_vec2(),
            MARK_STROKE,
            ink,
        );
    }

    fn paint_clear_mark(&self, scene: &mut dyn PaintScene, origin: Point, ink: Color) {
        let Some(r) = self.clear_rect else {
            return;
        };
        let inset = CLEAR_BOX * 0.25;
        let (x0, y0, x1, y1) = (r.x0 + inset, r.y0 + inset, r.x1 - inset, r.y1 - inset);
        let at = |x: f64, y: f64| Point::new(origin.x + x, origin.y + y);
        scene.stroke_line(at(x0, y0), at(x1, y1), MARK_STROKE, ink);
        scene.stroke_line(at(x1, y0), at(x0, y1), MARK_STROKE, ink);
    }
}

impl Widget for GlyphSearchFieldWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            INTRINSIC_WIDTH
        };
        let inner_w = (width - PAD_X * 2.0).max(0.0);
        let slot_bc = BoxConstraints::loose(Size::new(inner_w / 2.0, f64::INFINITY));
        let leading = self.leading.as_mut().map(|p| p.layout_child(ctx, &slot_bc));
        let trailing = self
            .trailing
            .as_mut()
            .map(|p| p.layout_child(ctx, &slot_bc));

        // Left to right: leading, then the input up to the right-hand parts.
        let leading_w = if self.search_glyph {
            Some(GLYPH_BOX)
        } else {
            leading.map(|s| s.width)
        };
        let input_x = PAD_X + leading_w.map_or(0.0, |w| w + GAP);
        let mut right = width - PAD_X;
        if let Some(s) = trailing {
            right -= s.width + GAP;
        }
        let clear_x = self.shows_clear().then(|| {
            right -= CLEAR_BOX;
            let x = right;
            right -= GAP;
            x
        });
        let input_w = (right - input_x).max(0.0);
        let input_bc =
            BoxConstraints::new(Size::new(input_w, 0.0), Size::new(input_w, f64::INFINITY));
        let input = self.input.layout_child(ctx, &input_bc);

        let content_h = [
            self.height.max(0.0),
            input.height,
            GLYPH_BOX,
            leading.map_or(0.0, |s| s.height),
            trailing.map_or(0.0, |s| s.height),
        ]
        .into_iter()
        .fold(0.0, f64::max);
        let size = bc.constrain(Size::new(width, content_h));
        self.size = size;
        let mid = size.height / 2.0;

        if let (Some(p), Some(s)) = (self.leading.as_mut(), leading) {
            p.set_origin(Point::new(PAD_X, mid - s.height / 2.0));
        }
        self.input
            .set_origin(Point::new(input_x, mid - input.height / 2.0));
        if let (Some(p), Some(s)) = (self.trailing.as_mut(), trailing) {
            p.set_origin(Point::new(
                size.width - PAD_X - s.width,
                mid - s.height / 2.0,
            ));
        }
        self.glyph_rect = self.search_glyph.then(|| {
            Rect::from_origin_size(
                Point::new(PAD_X, mid - GLYPH_BOX / 2.0),
                Size::new(GLYPH_BOX, GLYPH_BOX),
            )
        });
        self.clear_rect = clear_x.map(|x| {
            Rect::from_origin_size(
                Point::new(x, mid - CLEAR_BOX / 2.0),
                Size::new(CLEAR_BOX, CLEAR_BOX),
            )
        });
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // The paint pass's focus path is authoritative; ANDing the input's
        // live link keeps a focused slot child from lighting the ring.
        self.focused = self.enabled && ctx.has_focus() && self.input.holds_live_focus();
        let colors = resolve_colors(Theme::from_paint_ctx(ctx), self.enabled);
        let origin = ctx.origin();
        let size = ctx.size();
        let radius = clamp_radius(self.corner_radius, size);

        scene.fill_rounded_rect(origin, size, radius, colors.surface);
        if let Some(p) = self.leading.as_mut() {
            p.paint_child(ctx, scene);
        }
        self.input.paint_child(ctx, scene);
        if let Some(p) = self.trailing.as_mut() {
            p.paint_child(ctx, scene);
        }
        self.paint_search_glyph(scene, origin, colors.mark);
        let clear_ink = if self.clear_pressed {
            colors.mark_pressed
        } else {
            colors.mark
        };
        self.paint_clear_mark(scene, origin, clear_ink);

        stroke_box(scene, origin, size, radius, BORDER_WIDTH, colors.outline);
        if self.focused {
            stroke_box(scene, origin, size, radius, RING_WIDTH, colors.ring);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            for pod in [
                self.leading.as_mut(),
                Some(&mut self.input),
                self.trailing.as_mut(),
            ]
            .into_iter()
            .flatten()
            {
                route_event_single(pod, ctx, event);
            }
            return EventResult::Ignored;
        }
        if event.is_focus_routed() {
            // Only the pod holding the live focus link receives it.
            for pod in [
                Some(&mut self.input),
                self.trailing.as_mut(),
                self.leading.as_mut(),
            ]
            .into_iter()
            .flatten()
            {
                if route_event_single(pod, ctx, event) == EventResult::Handled {
                    return EventResult::Handled;
                }
            }
            return EventResult::Ignored;
        }
        match event {
            InputEvent::Pointer(p) => self.pointer(ctx, event, p),
            _ => self.route_by_position(ctx, event),
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        if let Some(p) = &self.leading {
            p.semantics_child(ctx);
        }
        self.input.semantics_child(ctx);
        if let Some(r) = self.clear_rect.filter(|_| self.shows_clear()) {
            let o = ctx.origin();
            ctx.push_node(Role::Button, |node| {
                node.set_label(CLEAR_LABEL);
                node.add_action(Action::Click);
                node.set_bounds(frust::accesskit::Rect {
                    x0: o.x + r.x0,
                    y0: o.y + r.y0,
                    x1: o.x + r.x1,
                    y1: o.y + r.y1,
                });
            });
        }
        if let Some(p) = &self.trailing {
            p.semantics_child(ctx);
        }
    }

    frust::authoring::visit_children!(leading, input, trailing);
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::authoring::text::TextContext;
    use frust::authoring::{BezPath, Key, Modifiers, NamedKey, PointerButton};
    use frust::{FrameTime, SizedBox};
    use frust_core::RenderRoot;
    use std::any::Any;

    /// The window every root rig lays out in; the field sits at its top.
    const WINDOW: Size = Size::new(320.0, 200.0);
    /// A point below the field, inside the window.
    const OUTSIDE: Point = Point::new(160.0, 150.0);

    #[derive(Default)]
    struct Recorder {
        rrects: Vec<(Point, Size, f64, Color)>,
        strokes: Vec<(Rect, f64, Color)>,
        lines: Vec<(Point, Point, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, r: f64, c: Color) {
            self.rrects.push((o, s, r, c));
        }
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.lines.push((p0, p1, c));
        }
        fn stroke_path(&mut self, o: Point, path: &BezPath, w: f64, brush: &Brush) {
            let color = match brush {
                Brush::Solid(c) => *c,
                _ => Color::TRANSPARENT,
            };
            self.strokes
                .push((path.bounding_box() + o.to_vec2(), w, color));
        }
    }

    impl Recorder {
        fn has_stroke(&self, width: f64, color: Color) -> bool {
            self.strokes
                .iter()
                .any(|(_, w, c)| *w == width && *c == color)
        }
    }

    #[derive(Default)]
    struct S {
        value: String,
        changes: Vec<String>,
        submits: Vec<String>,
        keys: Vec<Key>,
        taps: u32,
    }

    type Logic = Box<dyn FnMut(&mut S) -> GlyphSearchFieldView<S>>;

    /// A real render root driving one search field.
    struct Rig {
        root: RenderRoot<S, GlyphSearchFieldView<S>>,
        state: S,
        tcx: TextContext,
        logic: Logic,
    }

    impl Rig {
        fn new(
            theme: Option<Theme>,
            logic: impl FnMut(&mut S) -> GlyphSearchFieldView<S> + 'static,
        ) -> Self {
            let mut root = RenderRoot::new();
            if let Some(theme) = theme {
                root.set_theme(Box::new(theme));
            }
            let mut rig = Self {
                root,
                state: S::default(),
                tcx: TextContext::new(),
                logic: Box::new(logic),
            };
            rig.pass();
            rig
        }

        fn with_value(
            value: &str,
            logic: impl FnMut(&mut S) -> GlyphSearchFieldView<S> + 'static,
        ) -> Self {
            let mut rig = Self::new(None, logic);
            rig.state.value = value.to_string();
            rig.pass();
            rig
        }

        /// Rebuild, lay out and paint one frame.
        fn pass(&mut self) -> Recorder {
            self.root.rebuild(&mut self.logic, &mut self.state);
            self.root
                .layout_with_text(WINDOW, &mut self.tcx as &mut dyn Any);
            let mut rec = Recorder::default();
            self.root.paint(&mut rec, FrameTime::ZERO);
            rec
        }

        fn tap(&mut self, at: Point) {
            for phase in [PointerPhase::Down, PointerPhase::Up] {
                self.root.event(
                    &mut self.state,
                    &InputEvent::Pointer(PointerEvent {
                        phase,
                        position: at,
                        button: PointerButton::Primary,
                    }),
                );
            }
            self.pass();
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
            self.pass();
        }

        fn widget(&self) -> &GlyphSearchFieldWidget {
            let id = self.root.root_id().expect("root built");
            (self.root.tree().pod(id).expect("root pod").widget() as &dyn Any)
                .downcast_ref::<GlyphSearchFieldWidget>()
                .expect("the root is the search field")
        }

        fn input_centre(&self) -> Point {
            let p = &self.widget().input;
            Rect::from_origin_size(p.origin(), p.size()).center()
        }

        fn clear_centre(&self) -> Point {
            self.widget().clear_rect.expect("clear shown").center()
        }

        fn focused(&self) -> bool {
            self.root.is_focus_active() && self.widget().focused
        }
    }

    fn field(s: &mut S) -> GlyphSearchFieldView<S> {
        glyph_search_field(s.value.clone(), |s: &mut S, t: String| {
            s.changes.push(t.clone());
            s.value = t;
        })
        .placeholder("Filter")
    }

    fn layout_unrooted(view: &GlyphSearchFieldView<()>) -> GlyphSearchFieldWidget {
        let mut counter = 0u64;
        let mut w = View::<()>::build(view, &mut BuildCtx::new(&mut counter));
        let mut tcx = TextContext::new();
        let mut lctx = LayoutCtx::with_text_context(&mut tcx as &mut dyn Any);
        w.layout(&mut lctx, &BoxConstraints::loose(WINDOW));
        w
    }

    #[test]
    fn leading_input_clear_and_trailing_lay_out_in_order_inside_the_box() {
        let view = glyph_search_field::<()>("abc", |_, _| {})
            .clearable(true)
            .trailing(SizedBox::<()>(Some(30.0), Some(20.0)));
        let w = layout_unrooted(&view);
        assert_eq!(w.size, Size::new(WINDOW.width, DEFAULT_HEIGHT));

        let glyph = w.glyph_rect.expect("the default search glyph");
        let (io, is) = (w.input.origin(), w.input.size());
        let clear = w.clear_rect.expect("clear shown for a non-empty value");
        let trailing = w.trailing.as_ref().expect("trailing built");
        assert_eq!(glyph.x0, PAD_X);
        assert_eq!(io.x, glyph.x1 + GAP);
        assert!((io.x + is.width + GAP - clear.x0).abs() < 1e-9);
        assert!((clear.x1 + GAP - trailing.origin().x).abs() < 1e-9);
        assert_eq!(trailing.origin().x + 30.0, WINDOW.width - PAD_X);
        let mid = DEFAULT_HEIGHT / 2.0;
        assert_eq!(glyph.center().y, mid);
        assert_eq!(clear.center().y, mid);
        assert!((io.y + is.height / 2.0 - mid).abs() < 1e-9);
        assert_eq!(trailing.origin().y + 10.0, mid);

        // A leading view replaces the glyph; `no_leading` empties the slot.
        let lead = layout_unrooted(
            &glyph_search_field::<()>("", |_, _| {})
                .leading(SizedBox::<()>(Some(20.0), Some(20.0))),
        );
        assert!(lead.glyph_rect.is_none());
        assert_eq!(lead.leading.as_ref().unwrap().origin().x, PAD_X);
        assert_eq!(lead.input.origin().x, PAD_X + 20.0 + GAP);
        let bare = layout_unrooted(&glyph_search_field::<()>("", |_, _| {}).no_leading());
        assert!(bare.glyph_rect.is_none() && bare.leading.is_none());
        assert_eq!(bare.input.origin().x, PAD_X);
        assert_eq!(bare.input.size().width, WINDOW.width - PAD_X * 2.0);
    }

    #[test]
    fn text_size_passes_through_to_the_input_and_default_is_unchanged() {
        let default = layout_unrooted(&glyph_search_field::<()>("abc", |_, _| {}));
        let small = layout_unrooted(&glyph_search_field::<()>("abc", |_, _| {}).text_size(8.0));
        let large = layout_unrooted(&glyph_search_field::<()>("abc", |_, _| {}).text_size(40.0));
        assert!(small.input.size().height < default.input.size().height);
        assert!(large.input.size().height > default.input.size().height);
        let unset = glyph_search_field::<()>("abc", |_, _| {});
        assert!(unset.text_size.is_none(), "no size is passed by default");
    }

    #[test]
    fn a_rebuild_that_changes_only_the_text_size_relayouts() {
        let mut rig = Rig::new(None, |s: &mut S| {
            let size = if s.value.is_empty() { 8.0 } else { 40.0 };
            field(s).text_size(size)
        });
        let before = rig.widget().input.size().height;
        rig.state.value = "x".into();
        rig.pass();
        assert!(rig.widget().input.size().height > before);
    }

    #[test]
    fn the_clear_button_shows_only_when_clearable_with_a_value() {
        let empty = layout_unrooted(&glyph_search_field::<()>("", |_, _| {}).clearable(true));
        assert!(empty.clear_rect.is_none());
        let off = layout_unrooted(&glyph_search_field::<()>("abc", |_, _| {}));
        assert!(off.clear_rect.is_none());
    }

    #[test]
    fn typing_calls_on_change_and_enter_calls_on_submit() {
        let mut rig = Rig::new(None, |s: &mut S| {
            field(s).on_submit(|s: &mut S, t: String| s.submits.push(t))
        });
        let at = rig.input_centre();
        rig.tap(at);
        assert!(rig.focused(), "a tap on the input focuses it");
        rig.key(Key::Character("a".into()));
        rig.key(Key::Character("b".into()));
        assert_eq!(rig.state.changes, ["a", "ab"]);
        rig.key(Key::Named(NamedKey::Enter));
        assert_eq!(rig.state.submits, ["ab"]);
        assert!(rig.focused(), "Enter keeps focus");
    }

    #[test]
    fn the_clear_button_empties_the_value_and_keeps_focus() {
        let mut rig = Rig::with_value("abc", |s: &mut S| field(s).clearable(true));
        let at = rig.input_centre();
        rig.tap(at);
        assert!(rig.focused());
        let clear = rig.clear_centre();
        rig.tap(clear);
        assert_eq!(rig.state.changes, [""], "on_change got an empty string");
        assert_eq!(rig.state.value, "");
        assert!(rig.focused(), "the input kept focus");
        assert!(rig.widget().clear_rect.is_none(), "an empty value hides it");
        rig.key(Key::Character("x".into()));
        assert_eq!(rig.state.value, "x", "typing goes on into the input");
    }

    #[test]
    fn the_clear_button_on_an_unfocused_field_clears_without_focusing() {
        let mut rig = Rig::with_value("abc", |s: &mut S| field(s).clearable(true));
        let clear = rig.clear_centre();
        rig.tap(clear);
        assert_eq!(rig.state.value, "");
        assert!(!rig.root.is_focus_active());
    }

    #[test]
    fn a_tap_on_the_box_outside_the_input_focuses_it() {
        let mut rig = Rig::new(None, field);
        let glyph = rig.widget().glyph_rect.expect("glyph").center();
        rig.tap(glyph);
        assert!(rig.focused(), "a tap on the search glyph focuses the input");
        rig.tap(OUTSIDE);
        assert!(!rig.root.is_focus_active(), "a tap outside blurs it");
        rig.tap(Point::new(WINDOW.width - 2.0, DEFAULT_HEIGHT / 2.0));
        assert!(rig.focused(), "a tap on the right padding focuses it too");
    }

    #[test]
    fn a_trailing_button_press_runs_and_keeps_focus() {
        let mut rig = Rig::new(None, |s: &mut S| {
            field(s).trailing(frust::button("go", |s: &mut S| s.taps += 1))
        });
        let at = rig.input_centre();
        rig.tap(at);
        let button = rig.widget().trailing.as_ref().expect("trailing");
        let on_button = Rect::from_origin_size(button.origin(), button.size()).center();
        rig.tap(on_button);
        assert_eq!(rig.state.taps, 1, "the trailing button received the press");
        assert!(rig.focused(), "the input kept focus");
    }

    #[test]
    fn the_focus_ring_appears_while_focused_and_goes_on_blur() {
        let theme = crate::baseline();
        let ring = theme.scheme().primary;
        let mut rig = Rig::new(Some(theme), field);
        assert!(!rig.pass().has_stroke(RING_WIDTH, ring), "idle: no ring");
        let at = rig.input_centre();
        rig.tap(at);
        assert!(rig.pass().has_stroke(RING_WIDTH, ring), "focused: the ring");
        rig.tap(OUTSIDE);
        assert!(!rig.pass().has_stroke(RING_WIDTH, ring), "blurred: gone");
    }

    #[test]
    fn on_key_sees_arrow_down_and_can_consume_escape() {
        let mut rig = Rig::new(None, |s: &mut S| {
            field(s).on_key(|s: &mut S, k: &KeyEvent| {
                s.keys.push(k.key.clone());
                if k.key == Key::Named(NamedKey::Escape) {
                    KeyEventResult::Handled
                } else {
                    KeyEventResult::Ignored
                }
            })
        });
        let at = rig.input_centre();
        rig.tap(at);
        rig.key(Key::Named(NamedKey::ArrowDown));
        rig.key(Key::Named(NamedKey::Escape));
        assert_eq!(
            rig.state.keys,
            [
                Key::Named(NamedKey::ArrowDown),
                Key::Named(NamedKey::Escape)
            ]
        );
        assert!(rig.focused(), "a consumed Escape leaves focus alone");
        rig.key(Key::Character("q".into()));
        assert_eq!(rig.state.value, "q", "an ignored key reaches the input");

        // Without a handler the input's own Escape blurs it.
        let mut plain = Rig::new(None, field);
        let at = plain.input_centre();
        plain.tap(at);
        plain.key(Key::Named(NamedKey::Escape));
        assert!(!plain.root.is_focus_active());
    }

    #[test]
    fn a_disabled_field_takes_no_focus_shows_no_clear_and_dims_its_outline() {
        let mut rig = Rig::with_value("abc", |s: &mut S| field(s).clearable(true).enabled(false));
        assert!(rig.widget().clear_rect.is_none());
        let at = rig.input_centre();
        rig.tap(at);
        assert!(
            !rig.root.is_focus_active(),
            "a disabled input refuses focus"
        );
        let dimmed = resolve_colors(None, false).outline;
        assert_eq!(dimmed, OUTLINE.multiply_alpha(DISABLED_ALPHA));
        assert!(rig.pass().has_stroke(BORDER_WIDTH, dimmed));
        let update = rig.root.semantics();
        let (_, input) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TextInput)
            .expect("the input node");
        assert!(input.is_disabled());
    }

    fn clear_node(rig: &Rig) -> Option<frust::accesskit::NodeId> {
        rig.root
            .semantics()
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(CLEAR_LABEL))
            .map(|(id, _)| *id)
    }

    #[test]
    fn semantics_name_the_input_and_publish_a_clear_button() {
        let mut rig = Rig::with_value("abc", |s: &mut S| field(s).clearable(true));
        let update = rig.root.semantics();
        let (_, input) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TextInput)
            .expect("the input is the text field node");
        assert_eq!(input.label(), Some("Filter"), "named by the placeholder");
        let id = clear_node(&rig).expect("a Clear button node");
        let (_, node) = update.nodes.iter().find(|(n, _)| *n == id).unwrap();
        assert!(node.supports_action(Action::Click));

        rig.root
            .perform_accessibility_action(&mut rig.state, id, Action::Click);
        rig.pass();
        assert_eq!(rig.state.value, "", "an accessibility Click clears");
        assert!(
            clear_node(&rig).is_none(),
            "no clear node for an empty value"
        );

        let labelled = Rig::new(None, |s: &mut S| field(s).semantics_label("Search files"));
        let update = labelled.root.semantics();
        let (_, input) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TextInput)
            .expect("the input node");
        assert_eq!(input.label(), Some("Search files"));
    }

    #[test]
    fn a_non_baseline_theme_reaches_the_surface_outline_and_ring() {
        let (surface, outline, ring) = (
            Color::from_rgb8(0x12, 0x34, 0x56),
            Color::from_rgb8(0x65, 0x43, 0x21),
            Color::from_rgb8(0x0a, 0xbc, 0xde),
        );
        let mut theme = crate::baseline();
        for scheme in [&mut theme.light, &mut theme.dark] {
            scheme.surface = surface;
            scheme.outline = outline;
            scheme.primary = ring;
        }
        let mut rig = Rig::new(Some(theme), field);
        let rec = rig.pass();
        assert_eq!(rec.rrects[0].3, surface, "the box fill");
        assert!(rec.has_stroke(BORDER_WIDTH, outline));
        assert!(!rec.has_stroke(BORDER_WIDTH, OUTLINE));
        let at = rig.input_centre();
        rig.tap(at);
        assert!(rig.pass().has_stroke(RING_WIDTH, ring));
    }

    #[test]
    fn unthemed_paint_uses_the_fallbacks_and_the_corner_radius() {
        let view = glyph_search_field::<()>("abc", |_, _| {})
            .clearable(true)
            .corner_radius(5.0);
        let mut w = layout_unrooted(&view);
        let mut rec = Recorder::default();
        w.paint(&mut PaintCtx::new(Point::ZERO, w.size), &mut rec);
        assert_eq!(rec.rrects[0], (Point::ZERO, w.size, 5.0, SURFACE));
        assert!(rec.has_stroke(BORDER_WIDTH, OUTLINE));
        assert!(!rec.has_stroke(RING_WIDTH, RING), "no ring without focus");
        let marks = rec.lines.iter().filter(|(_, _, c)| *c == MUTED_INK).count();
        assert_eq!(
            marks, 3,
            "the glyph's handle and the clear mark's two strokes"
        );
    }
}
