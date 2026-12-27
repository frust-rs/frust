//! [`glyph_status_bar`]/[`GlyphStatusBarView`]: a thin status line made of
//! segments, as at the bottom of an editor or a terminal: a filled mode
//! segment, plain text segments, and trailing controls.
//!
//! ```ignore
//! glyph_status_bar(vec![
//!     status_segment("NORMAL").filled(BadgeVariant::Accent),
//!     status_segment("main").leading(dot).priority(2),
//!     status_segment("src/lib.rs").muted(true).priority(1),
//! ])
//! .trailing(vec![
//!     status_segment("Ln 12, Col 4").on_press(|s: &mut App| s.goto_line()),
//!     status_view(toggle),
//! ])
//! ```
//!
//! # Layout
//!
//! Segments sit in a row, each padded 0 x 10. A hairline separates two
//! adjacent plain segments of a group; a filled segment never has one beside
//! it. The leading group starts at the left edge, the trailing group ends at
//! the right edge. The bar is [`GlyphStatusBarView::height`] tall (default 28)
//! and fills the width it is given; its text is the theme's monospace face at
//! a small size, bold on a filled segment.
//!
//! When the width is short the bar gives way in two steps, and never overflows
//! its width. First, text segments ellipsize towards their
//! [`StatusSegment::min_width`] (default 48, never below the leading view plus
//! a stub of text); second, segments with a [`StatusSegment::priority`] above
//! 0 disappear, the lowest priority first (the later of two equals first),
//! until the rest fit. A segment of priority 0 (the default) is never
//! dropped; a bar of nothing but those squeezes them below their minimum and
//! clips, rather than overflow. A view segment ([`status_view`]) cannot
//! shrink: it is only ever dropped or squeezed.
//!
//! # Input
//!
//! A segment with [`StatusSegment::on_press`] is a button: hover and press
//! washes, fire-on-up-inside on the primary button. Leading and view
//! segments' own controls see the pointer first, so a press such as a toggle
//! handles never reaches the segment around it. A rebuild that changes how
//! many segments either group holds drops a press in flight.
//!
//! [`StatusSegment::on_press_at`] is the same button, but its callback also
//! receives the segment's rectangle in window coordinates, the space a
//! [`glyph_popover`](crate::popover::glyph_popover) or
//! [`glyph_menu`](crate::menu::glyph_menu) anchor uses, so a popover or menu
//! can open anchored to the segment that was pressed. An accessibility click
//! delivers the same rectangle.
//!
//! # Colours, type and shape
//!
//! Every colour comes from the theme's scheme (and its status palette for a
//! filled success/warning/info tone) with an unthemed constant per value. The
//! bar's background is `surface_container` unless [`GlyphStatusBarView::fill`]
//! sets it; the hairline and segment inks are unchanged. The face is
//! [`Theme::monospace_family`] with Glyph's IBM Plex Mono stack unthemed. A
//! theme swap reshapes the text in the new face.
//!
//! # Semantics
//!
//! The bar is a `Role::Toolbar` (the pinned accesskit has it); each text
//! segment is a `Label`, and each pressable one a `Button` with a click
//! action, with the segment's rectangle as its bounds. Leading and view
//! segments keep their own nodes inside the toolbar.

use std::rc::Rc;

use frust::StatusPalette;
use frust::Theme;
use frust::authoring::text::{FontFamily, FontWeight, GenericSlot, TextStyle};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedArgCallback, EventCtx,
    EventResult, InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerPhase, Role, SemanticsCtx,
    TypedArgCallback, View, Widget,
};
use kurbo::{Point, Rect, Size};
use peniko::Color;

use crate::badge::BadgeVariant;
use crate::list::{GlyphLabel, resolve_colors, resolve_press_base, with_alpha};
use crate::press::presses;
use crate::slot::reconcile_view_slot;

/// A view-held, typed segment-press callback (erased on build).
type OnPress<State> = Rc<dyn Fn(&mut State)>;
/// Like [`OnPress`], also handed the segment's window rectangle.
type OnPressAt<State> = TypedArgCallback<State, Rect>;

/// The bar's default height, in logical px.
const DEFAULT_HEIGHT: f64 = 28.0;
/// A segment's horizontal padding, each side.
const PAD_X: f64 = 10.0;
/// The gap between a segment's leading view and its text.
const LEAD_GAP: f64 = 6.0;
/// A separator's width.
const SEP_W: f64 = 1.0;
/// A separator's inset from the bar's top and bottom edges.
const SEP_INSET: f64 = 7.0;
/// The hairline on top of the bar.
const HAIRLINE: f64 = 1.0;
/// The default floor a text segment ellipsizes down to (its whole width).
const DEFAULT_MIN_WIDTH: f64 = 48.0;
/// The least text a shrunken text segment keeps (about an ellipsis).
const TEXT_STUB: f64 = 8.0;
/// The segment text size, in logical px.
const FONT_SIZE: f32 = 11.0;
/// The hover wash alpha over the segment's ink.
const HOVER_WASH_ALPHA: f32 = 0.06;
/// The pressed wash alpha over the segment's ink.
const PRESS_WASH_ALPHA: f32 = 0.12;

// ---- Unthemed fallback constants for filled tones (Glyph dark values) ----

const TONE_INK: Color = Color::from_rgb8(0x10, 0x15, 0x1e);
const TONE_SUCCESS: Color = Color::from_rgb8(0x5f, 0xd8, 0x8f);
const TONE_WARNING: Color = Color::from_rgb8(0xf5, 0xc8, 0x60);
const TONE_ERROR: Color = Color::from_rgb8(0xff, 0x6b, 0x6b);
const TONE_INFO: Color = Color::from_rgb8(0x5e, 0xc8, 0xd8);
const TONE_NEUTRAL: Color = Color::from_rgb8(0x3e, 0x3f, 0x44);
const TONE_NEUTRAL_INK: Color = Color::from_rgb8(0xf2, 0xea, 0xd9);
const TONE_ACCENT: Color = Color::from_rgb8(0xff, 0xb6, 0x27);

/// One segment of a [`GlyphStatusBarView`]. Built by [`status_segment`] or
/// [`status_view`]; see the [module docs](self).
pub struct StatusSegment<State: 'static> {
    text: String,
    filled: Option<BadgeVariant>,
    muted: bool,
    leading: Option<AnyView<State>>,
    view: Option<AnyView<State>>,
    on_press: Option<OnPress<State>>,
    on_press_at: Option<OnPressAt<State>>,
    min_width: Option<f64>,
    priority: u8,
}

/// A text segment.
pub fn status_segment<State: 'static>(text: impl Into<String>) -> StatusSegment<State> {
    StatusSegment {
        text: text.into(),
        filled: None,
        muted: false,
        leading: None,
        view: None,
        on_press: None,
        on_press_at: None,
        min_width: None,
        priority: 0,
    }
}

/// A segment holding an arbitrary control, such as a toggle.
pub fn status_view<State: 'static>(view: impl View<State>) -> StatusSegment<State> {
    StatusSegment {
        view: Some(AnyView::new(view)),
        ..status_segment("")
    }
}

impl<State: 'static> StatusSegment<State> {
    /// Fill the segment with a block in `variant`'s tone and set its text in
    /// bold contrasting ink: a mode indicator.
    pub fn filled(mut self, variant: BadgeVariant) -> Self {
        self.filled = Some(variant);
        self
    }

    /// Set the text in the muted ink. Ignored on a filled segment.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// Put `view` (an icon or a dot) before the text.
    pub fn leading(mut self, view: impl View<State>) -> Self {
        self.leading = Some(AnyView::new(view));
        self
    }

    /// Make the segment a button: fire `on_press(state)` on a release inside
    /// it, with hover and press washes. Not called when
    /// [`on_press_at`](Self::on_press_at) is also set.
    pub fn on_press<F: Fn(&mut State) + 'static>(mut self, on_press: F) -> Self {
        self.on_press = Some(Rc::new(on_press));
        self
    }

    /// Like [`on_press`](Self::on_press), but `on_press_at` also receives the
    /// segment's rectangle in **window coordinates**, ready to anchor a
    /// [`glyph_popover`](crate::popover::glyph_popover) or
    /// [`glyph_menu`](crate::menu::glyph_menu) to the segment.
    ///
    /// Takes precedence over `on_press`: with both set, only this callback
    /// fires, whichever was set first.
    pub fn on_press_at<F: Fn(&mut State, Rect) + 'static>(mut self, on_press_at: F) -> Self {
        self.on_press_at = Some(Rc::new(on_press_at));
        self
    }

    /// The width the segment ellipsizes down to when the bar is short
    /// (default 48, including padding and the leading view).
    pub fn min_width(mut self, min_width: f64) -> Self {
        self.min_width = Some(min_width.max(0.0));
        self
    }

    /// Drop order on a short bar: segments with a priority above 0 disappear
    /// lowest first. The default 0 is never dropped.
    pub fn priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }
}

/// A declarative Glyph status bar. See the [module docs](self).
pub struct GlyphStatusBarView<State: 'static> {
    leading: Vec<StatusSegment<State>>,
    trailing: Vec<StatusSegment<State>>,
    height: f64,
    divider: bool,
    fill: Option<Color>,
}

/// Create a status bar whose `leading` segments start at the left edge.
pub fn glyph_status_bar<State: 'static>(
    leading: Vec<StatusSegment<State>>,
) -> GlyphStatusBarView<State> {
    GlyphStatusBarView {
        leading,
        trailing: Vec::new(),
        height: DEFAULT_HEIGHT,
        divider: true,
        fill: None,
    }
}

impl<State: 'static> GlyphStatusBarView<State> {
    /// The right-aligned group.
    pub fn trailing(mut self, trailing: Vec<StatusSegment<State>>) -> Self {
        self.trailing = trailing;
        self
    }

    /// The bar's height (default 28).
    pub fn height(mut self, height: f64) -> Self {
        self.height = height.max(0.0);
        self
    }

    /// Draw (or omit) the hairline on top of the bar. Default `true`.
    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }

    /// The bar's background colour, in place of the theme's `surface_container`.
    /// Unset, the background follows the theme.
    pub fn fill(mut self, fill: Color) -> Self {
        self.fill = Some(fill);
        self
    }

    fn all(&self) -> impl Iterator<Item = &StatusSegment<State>> {
        self.leading.iter().chain(self.trailing.iter())
    }
}

/// One segment's retained state.
struct SegWidget {
    text: String,
    /// Shaped unbounded: the text's natural width.
    measure: GlyphLabel,
    /// Shaped one line, ellipsized at the width the segment leaves it.
    label: GlyphLabel,
    filled: Option<BadgeVariant>,
    muted: bool,
    leading: Option<ChildPod>,
    view: Option<ChildPod>,
    /// The press callback, taking the segment's window rectangle; a plain
    /// `on_press` is adapted to ignore it.
    on_press: Option<ErasedArgCallback<Rect>>,
    min_width: Option<f64>,
    priority: u8,
    /// Whether the segment fits on the bar (set by layout).
    visible: bool,
    /// The segment's rectangle in the bar's local space (set by layout).
    rect: Rect,
    /// The text's origin in the bar's local space, and the size it shaped to.
    text_origin: Point,
    text_size: Size,
}

impl SegWidget {
    fn build<State: 'static>(seg: &StatusSegment<State>, ctx: &mut BuildCtx<'_>) -> Self {
        Self {
            text: seg.text.clone(),
            measure: GlyphLabel::new(seg.text.clone()),
            label: GlyphLabel::single_line(seg.text.clone()),
            filled: seg.filled,
            muted: seg.muted,
            leading: seg
                .leading
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            view: seg
                .view
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            on_press: press_callback(seg),
            min_width: seg.min_width,
            priority: seg.priority,
            visible: true,
            rect: Rect::ZERO,
            text_origin: Point::ORIGIN,
            text_size: Size::ZERO,
        }
    }

    fn update<State: 'static>(
        &mut self,
        prev: &StatusSegment<State>,
        next: &StatusSegment<State>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.text != next.text {
            self.text = next.text.clone();
            self.measure = GlyphLabel::new(next.text.clone());
            self.label = GlyphLabel::single_line(next.text.clone());
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if self.filled != next.filled
            || self.muted != next.muted
            || self.min_width != next.min_width
            || self.priority != next.priority
        {
            self.filled = next.filled;
            self.muted = next.muted;
            self.min_width = next.min_width;
            self.priority = next.priority;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        flags |= reconcile_view_slot(
            prev.leading.as_ref(),
            next.leading.as_ref(),
            &mut self.leading,
            ctx,
        );
        flags |= reconcile_view_slot(prev.view.as_ref(), next.view.as_ref(), &mut self.view, ctx);
        // A cheap closure swap, so the newest app state is captured.
        self.on_press = press_callback(next);
        flags
    }

    fn teardown<State: 'static>(&mut self, seg: &StatusSegment<State>, ctx: &mut BuildCtx<'_>) {
        if let (Some(v), Some(p)) = (&seg.leading, self.leading.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (&seg.view, self.view.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
    }

    fn has_text(&self) -> bool {
        !self.text.is_empty()
    }

    /// This segment's text style under `theme`.
    fn text_style(&self, theme: Option<&Theme>) -> TextStyle {
        let (_, _, _, _, _, ink, muted) = resolve_colors(theme);
        let (color, weight) = match self.filled {
            Some(variant) => (tone(theme, variant).1, FontWeight::BOLD),
            None if self.muted => (muted, FontWeight::REGULAR),
            None => (ink, FontWeight::REGULAR),
        };
        TextStyle::new(FONT_SIZE, color)
            .with_family(theme.map_or_else(unthemed_face, Theme::monospace_family))
            .with_weight(weight)
    }
}

/// The one callback a press on `seg` runs: `on_press_at` when set, else
/// `on_press`, erased to a common shape.
fn press_callback<State: 'static>(seg: &StatusSegment<State>) -> Option<ErasedArgCallback<Rect>> {
    if let Some(on_press_at) = &seg.on_press_at {
        return Some(frust::authoring::erase_callback_arg(on_press_at));
    }
    let mut on_press = frust::authoring::erase_callback(seg.on_press.as_ref()?);
    Some(Box::new(move |ctx, _| on_press(ctx)))
}

/// Glyph's UI face stack, the unthemed family.
fn unthemed_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// `(block, ink)` for a filled segment of `variant`.
fn tone(theme: Option<&Theme>, variant: BadgeVariant) -> (Color, Color) {
    let Some(theme) = theme else {
        return match variant {
            BadgeVariant::Success => (TONE_SUCCESS, TONE_INK),
            BadgeVariant::Warning => (TONE_WARNING, TONE_INK),
            BadgeVariant::Error => (TONE_ERROR, TONE_INK),
            BadgeVariant::Info => (TONE_INFO, TONE_INK),
            BadgeVariant::Neutral => (TONE_NEUTRAL, TONE_NEUTRAL_INK),
            BadgeVariant::Accent => (TONE_ACCENT, TONE_INK),
        };
    };
    let s = theme.scheme();
    let status = theme.extension::<StatusPalette>();
    match variant {
        BadgeVariant::Success => match status {
            Some(p) => {
                let c = p.colors(theme.brightness);
                (c.success, c.on_success)
            }
            None => (s.primary, s.on_primary),
        },
        BadgeVariant::Warning => match status {
            Some(p) => {
                let c = p.colors(theme.brightness);
                (c.warning, c.on_warning)
            }
            None => (s.primary, s.on_primary),
        },
        BadgeVariant::Info => match status {
            Some(p) => {
                let c = p.colors(theme.brightness);
                (c.info, c.on_info)
            }
            None => (s.primary, s.on_primary),
        },
        BadgeVariant::Error => (s.error, s.on_error),
        BadgeVariant::Neutral => (s.surface_container_highest, s.on_surface),
        BadgeVariant::Accent => (s.primary, s.on_primary),
    }
}

/// The retained widget for a [`GlyphStatusBarView`].
pub struct GlyphStatusBarWidget {
    /// Leading group then trailing group.
    segs: Vec<SegWidget>,
    /// How many of `segs` belong to the leading group.
    lead_count: usize,
    height: f64,
    divider: bool,
    /// The background override; `None` follows the theme.
    fill: Option<Color>,
    /// The segment under the pointer.
    hovered: Option<usize>,
    /// The segment a press is armed on.
    armed: Option<usize>,
    /// Whether the pointer is still inside the armed segment.
    pressed: bool,
    /// Whether the bar holds the active gesture.
    captured: bool,
    /// Separator x positions from the last layout.
    seps: Vec<f64>,
    size: Size,
    /// The bar's origin in window coordinates, as of the last paint.
    window_origin: Point,
}

impl<State: 'static> View<State> for GlyphStatusBarView<State> {
    type Element = GlyphStatusBarWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphStatusBarWidget {
        GlyphStatusBarWidget {
            segs: self.all().map(|s| SegWidget::build(s, ctx)).collect(),
            lead_count: self.leading.len(),
            height: self.height,
            divider: self.divider,
            fill: self.fill,
            hovered: None,
            armed: None,
            pressed: false,
            captured: false,
            seps: Vec::new(),
            size: Size::ZERO,
            window_origin: Point::ORIGIN,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphStatusBarWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        // Segments reconcile by position: a count change can put another
        // segment at an armed or hovered index.
        let shifted =
            prev.leading.len() != self.leading.len() || prev.trailing.len() != self.trailing.len();
        if prev.height != self.height
            || prev.divider != self.divider
            || element.lead_count != self.leading.len()
        {
            element.height = self.height;
            element.divider = self.divider;
            element.lead_count = self.leading.len();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.fill != self.fill {
            element.fill = self.fill;
            flags |= ChangeFlags::PAINT;
        }
        let old: Vec<&StatusSegment<State>> = prev.all().collect();
        let new: Vec<&StatusSegment<State>> = self.all().collect();
        for (i, (a, b)) in old.iter().zip(&new).enumerate() {
            flags |= element.segs[i].update(a, b, ctx);
        }
        for seg in new.iter().skip(old.len()) {
            element.segs.push(SegWidget::build(seg, ctx));
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        while element.segs.len() > new.len() {
            let i = element.segs.len() - 1;
            if let Some(mut gone) = element.segs.pop() {
                gone.teardown(old[i], ctx);
            }
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        // Losing the armed segment, or its `on_press`, or a shift of the
        // indices drops the gesture.
        let armed_gone = element.armed.is_some_and(|i| {
            shifted
                || element
                    .segs
                    .get(i)
                    .is_none_or(|s| s.on_press.is_none() || !s.visible)
        });
        if armed_gone {
            element.armed = None;
            element.pressed = false;
            element.captured = false;
            flags |= ChangeFlags::PAINT;
        }
        if element
            .hovered
            .is_some_and(|i| shifted || i >= element.segs.len())
        {
            element.hovered = None;
            flags |= ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut GlyphStatusBarWidget, ctx: &mut BuildCtx<'_>) {
        for (seg, el) in self.all().zip(element.segs.iter_mut()) {
            el.teardown(seg, ctx);
        }
    }
}

impl GlyphStatusBarWidget {
    /// The visible segment under local `pos`.
    fn seg_at(&self, pos: Point) -> Option<usize> {
        self.segs
            .iter()
            .position(|s| s.visible && s.rect.contains(pos))
    }

    /// The visible child pods, topmost (trailing) first.
    fn pods_mut(&mut self) -> Vec<&mut ChildPod> {
        self.segs
            .iter_mut()
            .rev()
            .filter(|s| s.visible)
            .flat_map(|s| [s.view.as_mut(), s.leading.as_mut()])
            .flatten()
            .collect()
    }

    /// Offer `event` to the child views: a gesture one captured goes to it
    /// alone, wherever the pointer is; otherwise the first to handle it wins.
    fn route_to_children(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let mut pods = self.pods_mut();
        if !event.is_broadcast()
            && !event.is_focus_routed()
            && let Some(pod) = pods.iter_mut().find(|pod| pod.is_active())
        {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        for pod in pods {
            if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                return EventResult::Handled;
            }
        }
        EventResult::Ignored
    }

    /// Whether the segment at `i` is a button.
    fn pressable(&self, i: usize) -> bool {
        self.segs
            .get(i)
            .is_some_and(|s| s.visible && s.on_press.is_some())
    }
}

/// Whether a separator sits between neighbouring segments `a` and `b`.
fn separated(a: &SegWidget, b: &SegWidget) -> bool {
    a.filled.is_none() && b.filled.is_none()
}

/// The separators the visible segments of `group` (indices) carry.
fn count_seps(segs: &[SegWidget], group: &[usize]) -> usize {
    group
        .windows(2)
        .filter(|w| separated(&segs[w[0]], &segs[w[1]]))
        .count()
}

impl Widget for GlyphStatusBarWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve every style up front so the immutable theme borrow ends
        // before the `&mut ctx` shaping calls below.
        let theme = Theme::from_layout_ctx(ctx);
        let styles: Vec<TextStyle> = self.segs.iter().map(|s| s.text_style(theme)).collect();

        let bound = bc.max().width;
        let bounded = bound.is_finite();
        let height = bc.constrain(Size::new(0.0, self.height)).height;
        let child_bc = BoxConstraints::loose(Size::new(
            if bounded { bound } else { f64::INFINITY },
            height,
        ));

        // Natural and minimum outer widths.
        let n = self.segs.len();
        let mut natural = vec![0.0; n];
        let mut minimum = vec![0.0; n];
        let mut lead_w = vec![0.0; n];
        let mut view_w = vec![0.0; n];
        for (i, seg) in self.segs.iter_mut().enumerate() {
            lead_w[i] = seg
                .leading
                .as_mut()
                .map_or(0.0, |p| p.layout_child(ctx, &child_bc).width);
            view_w[i] = seg
                .view
                .as_mut()
                .map_or(0.0, |p| p.layout_child(ctx, &child_bc).width);
            let text_w = if seg.has_text() {
                seg.measure.layout(ctx, &styles[i], None).width
            } else {
                0.0
            };
            let parts = [lead_w[i], text_w, view_w[i]];
            let gaps = parts.iter().filter(|w| **w > 0.0).count().saturating_sub(1);
            let outer = PAD_X * 2.0 + parts.iter().sum::<f64>() + LEAD_GAP * gaps as f64;
            natural[i] = outer;
            minimum[i] = if seg.has_text() {
                let lead = if lead_w[i] > 0.0 { LEAD_GAP } else { 0.0 };
                let floor = PAD_X * 2.0 + lead_w[i] + lead + view_w[i] + TEXT_STUB;
                seg.min_width
                    .unwrap_or(DEFAULT_MIN_WIDTH)
                    .max(floor)
                    .min(outer)
            } else {
                outer
            };
        }

        // Fit: drop by priority until the minimums fit.
        let lead_n = self.lead_count.min(n);
        let mut vis = vec![true; n];
        let groups = |vis: &[bool]| -> (Vec<usize>, Vec<usize>) {
            (
                (0..lead_n).filter(|&i| vis[i]).collect(),
                (lead_n..n).filter(|&i| vis[i]).collect(),
            )
        };
        let seps_of = |segs: &[SegWidget], vis: &[bool]| {
            let (a, b) = groups(vis);
            (count_seps(segs, &a) + count_seps(segs, &b)) as f64 * SEP_W
        };
        if bounded {
            loop {
                let total: f64 = (0..n).filter(|&i| vis[i]).map(|i| minimum[i]).sum::<f64>()
                    + seps_of(&self.segs, &vis);
                if total <= bound {
                    break;
                }
                let victim = (0..n)
                    .filter(|&i| vis[i] && self.segs[i].priority > 0)
                    .min_by_key(|&i| (self.segs[i].priority, std::cmp::Reverse(i)));
                match victim {
                    Some(v) => vis[v] = false,
                    None => break,
                }
            }
        }

        // Widths: naturals, shrunk towards the minimums, squeezed as a last
        // resort.
        let seps_w = seps_of(&self.segs, &vis);
        let mut widths = natural.clone();
        if bounded {
            let avail = (bound - seps_w).max(0.0);
            let total_nat: f64 = (0..n).filter(|&i| vis[i]).map(|i| natural[i]).sum();
            let total_min: f64 = (0..n).filter(|&i| vis[i]).map(|i| minimum[i]).sum();
            if total_nat > avail {
                if total_min <= avail {
                    let excess = total_nat - avail;
                    let capacity = total_nat - total_min;
                    for i in (0..n).filter(|&i| vis[i]) {
                        widths[i] = natural[i] - excess * (natural[i] - minimum[i]) / capacity;
                    }
                } else {
                    let scale = if total_min > 0.0 {
                        avail / total_min
                    } else {
                        0.0
                    };
                    for i in (0..n).filter(|&i| vis[i]) {
                        widths[i] = minimum[i] * scale;
                    }
                }
            }
        }

        let used: f64 = (0..n).filter(|&i| vis[i]).map(|i| widths[i]).sum::<f64>() + seps_w;
        let width = if bounded { bound } else { used };
        let size = bc.constrain(Size::new(width, height));
        self.size = size;

        // Place: leading group from the left, trailing group to the right.
        self.seps.clear();
        let (lead_g, trail_g) = groups(&vis);
        let group_w = |g: &[usize]| {
            g.iter().map(|&i| widths[i]).sum::<f64>() + count_seps(&self.segs, g) as f64 * SEP_W
        };
        let lead_end = group_w(&lead_g);
        let trail_start = (size.width - group_w(&trail_g)).max(lead_end);
        for (g, start) in [(&lead_g, 0.0), (&trail_g, trail_start)] {
            let mut x = start;
            for (k, &i) in g.iter().enumerate() {
                if k > 0 && separated(&self.segs[g[k - 1]], &self.segs[i]) {
                    self.seps.push(x + SEP_W / 2.0);
                    x += SEP_W;
                }
                self.segs[i].rect = Rect::new(x, 0.0, x + widths[i], size.height);
                x += widths[i];
            }
        }

        // Fill each visible segment: leading view, text, view.
        for (i, seg) in self.segs.iter_mut().enumerate() {
            seg.visible = vis[i];
            if !vis[i] {
                continue;
            }
            let r = seg.rect;
            let inner_w = (r.width() - PAD_X * 2.0).max(0.0);
            let mut x = r.x0 + PAD_X;
            let mut first = true;
            let gap = |first: &mut bool| {
                let g = if *first { 0.0 } else { LEAD_GAP };
                *first = false;
                g
            };
            if let Some(p) = seg.leading.as_mut() {
                x += gap(&mut first);
                if p.size().width > inner_w {
                    p.layout_child(ctx, &BoxConstraints::loose(Size::new(inner_w, size.height)));
                }
                p.set_origin(Point::new(x, (size.height - p.size().height) / 2.0));
                x += p.size().width;
            }
            let view_nat = view_w[i];
            if seg.has_text() {
                x += gap(&mut first);
                let nat = seg.measure.layout(ctx, &styles[i], None);
                let room =
                    (r.x1 - PAD_X - x - view_nat - if view_nat > 0.0 { LEAD_GAP } else { 0.0 })
                        .max(1.0);
                let cap = if room + 0.5 >= nat.width {
                    None
                } else {
                    Some(room as f32)
                };
                seg.text_size = seg.label.layout(ctx, &styles[i], cap);
                seg.text_origin = Point::new(x, (size.height - seg.text_size.height) / 2.0);
                x += seg.text_size.width;
            } else {
                seg.text_size = Size::ZERO;
            }
            if let Some(p) = seg.view.as_mut() {
                x += gap(&mut first);
                let room = (r.x1 - PAD_X - x).max(0.0);
                if p.size().width > room {
                    p.layout_child(ctx, &BoxConstraints::loose(Size::new(room, size.height)));
                }
                p.set_origin(Point::new(x, (size.height - p.size().height) / 2.0));
            }
        }
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (themed_bg, _, divider, _, _, _, _) = resolve_colors(theme);
        let bg = self.fill.unwrap_or(themed_bg);
        let press_base = resolve_press_base(theme);
        let o = ctx.origin();
        let size = ctx.size();
        // Source of `on_press_at`'s window rectangle: the event pass only knows
        // parent-relative positions, while `PaintCtx::origin` is absolute, and
        // a press can only land on a bar that has been painted where it is.
        self.window_origin = o;

        // Hover is authoritative here: the link can leave unheard.
        if self.hovered.is_some() && !ctx.is_hovered() && !self.captured {
            self.hovered = None;
        }

        let tones: Vec<Option<(Color, Color)>> = self
            .segs
            .iter()
            .map(|s| s.filled.map(|v| tone(theme, v)))
            .collect();
        scene.push_clip(o, size);
        scene.fill_rect(o, size, bg);
        for i in 0..self.segs.len() {
            if !self.segs[i].visible {
                continue;
            }
            let r = self.segs[i].rect;
            let origin = o + r.origin().to_vec2();
            let seg_size = r.size();
            let ink = match tones[i] {
                Some((block, ink)) => {
                    scene.fill_rect(origin, seg_size, block);
                    ink
                }
                None => press_base,
            };
            if self.segs[i].on_press.is_some() {
                let wash = if self.armed == Some(i) && self.pressed {
                    Some(PRESS_WASH_ALPHA)
                } else if self.hovered == Some(i) && self.armed.is_none() {
                    Some(HOVER_WASH_ALPHA)
                } else {
                    None
                };
                if let Some(alpha) = wash {
                    scene.fill_rect(origin, seg_size, with_alpha(ink, alpha));
                }
            }
            if let Some(p) = self.segs[i].leading.as_mut() {
                p.paint_child(ctx, scene);
            }
            if self.segs[i].has_text() {
                self.segs[i]
                    .label
                    .paint(o + self.segs[i].text_origin.to_vec2(), scene);
            }
            if let Some(p) = self.segs[i].view.as_mut() {
                p.paint_child(ctx, scene);
            }
        }
        for &x in &self.seps {
            scene.stroke_line(
                Point::new(o.x + x, o.y + SEP_INSET),
                Point::new(o.x + x, o.y + size.height - SEP_INSET),
                SEP_W,
                divider,
            );
        }
        scene.pop_clip();

        if self.divider {
            let y = o.y + HAIRLINE / 2.0;
            scene.stroke_line(
                Point::new(o.x, y),
                Point::new(o.x + size.width, y),
                HAIRLINE,
                divider,
            );
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(p) = event else {
            // Broadcasts and focus-routed events belong to the children.
            return self.route_to_children(ctx, event);
        };
        if self.captured {
            return match p.phase {
                PointerPhase::Down => EventResult::Handled,
                PointerPhase::Move => {
                    let inside = self
                        .armed
                        .and_then(|i| self.segs.get(i))
                        .is_some_and(|s| s.rect.contains(p.position));
                    if inside != self.pressed {
                        self.pressed = inside;
                        ctx.request_redraw();
                    }
                    EventResult::Handled
                }
                PointerPhase::Up => {
                    let fire = self.pressed;
                    let armed = self.armed.take();
                    self.captured = false;
                    self.pressed = false;
                    let to_window = self.window_origin.to_vec2();
                    if fire
                        && let Some(seg) = armed.and_then(|i| self.segs.get_mut(i))
                        && let Some(cb) = seg.on_press.as_mut()
                    {
                        cb(ctx, seg.rect + to_window);
                    }
                    ctx.request_redraw();
                    EventResult::Handled
                }
                PointerPhase::Cancel => {
                    self.armed = None;
                    self.captured = false;
                    self.pressed = false;
                    ctx.request_redraw();
                    EventResult::Handled
                }
            };
        }
        // A child's own interactive view (or its live gesture) comes first.
        if self.route_to_children(ctx, event) == EventResult::Handled {
            return EventResult::Handled;
        }
        let local = Rect::from_origin_size(Point::ORIGIN, self.size).contains(p.position);
        match p.phase {
            PointerPhase::Move => {
                let over = self.seg_at(p.position).filter(|&i| self.pressable(i));
                if over != self.hovered {
                    self.hovered = over;
                    ctx.request_redraw();
                }
                if local {
                    ctx.claim_hover();
                }
                EventResult::Ignored
            }
            PointerPhase::Down if presses(p) => {
                match self.seg_at(p.position).filter(|&i| self.pressable(i)) {
                    Some(i) => {
                        self.armed = Some(i);
                        self.pressed = true;
                        self.captured = true;
                        ctx.capture_pointer();
                        ctx.request_redraw();
                        EventResult::Handled
                    }
                    None => EventResult::Ignored,
                }
            }
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_container(
            Role::Toolbar,
            |_| {},
            |ctx| {
                let origin = ctx.origin();
                for seg in self.segs.iter().filter(|s| s.visible) {
                    if seg.has_text() {
                        let role = if seg.on_press.is_some() {
                            Role::Button
                        } else {
                            Role::Label
                        };
                        ctx.push_node(role, |node| {
                            node.set_label(seg.text.as_str());
                            if seg.on_press.is_some() {
                                node.add_action(Action::Click);
                            }
                            node.set_bounds(frust::accesskit::Rect {
                                x0: origin.x + seg.rect.x0,
                                y0: origin.y + seg.rect.y0,
                                x1: origin.x + seg.rect.x1,
                                y1: origin.y + seg.rect.y1,
                            });
                        });
                    }
                    if let Some(p) = &seg.leading {
                        p.semantics_child(ctx);
                    }
                    if let Some(p) = &seg.view {
                        p.semantics_child(ctx);
                    }
                }
            },
        );
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for seg in &self.segs {
            if let Some(p) = &seg.leading {
                visitor(p);
            }
            if let Some(p) = &seg.view {
                visitor(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::Any;

    use frust::SizedBox;
    use frust::authoring::text::TextContext;
    use peniko::Brush;

    #[derive(Default)]
    struct Recorder {
        /// Every filled rect as `(origin, size, colour)`.
        fills: Vec<(Point, Size, Color)>,
        /// Every stroked line as `(p0, p1, colour)`.
        strokes: Vec<(Point, Point, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.fills.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.strokes.push((p0, p1, c));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
    }

    fn build<S: 'static>(view: &GlyphStatusBarView<S>) -> GlyphStatusBarWidget {
        let mut counter = 0u64;
        View::<S>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout_at(w: &mut GlyphStatusBarWidget, width: f64, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(
            &mut lctx,
            &BoxConstraints::new(Size::new(width, 0.0), Size::new(width, f64::INFINITY)),
        )
    }

    fn paint(w: &mut GlyphStatusBarWidget, size: Size, theme: Option<&Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    fn seg(text: &str) -> StatusSegment<()> {
        status_segment(text)
    }

    fn visible(w: &GlyphStatusBarWidget) -> Vec<usize> {
        (0..w.segs.len()).filter(|&i| w.segs[i].visible).collect()
    }

    /// The right edge of the right-most visible segment.
    fn right_edge(w: &GlyphStatusBarWidget) -> f64 {
        w.segs
            .iter()
            .filter(|s| s.visible)
            .map(|s| s.rect.x1)
            .fold(0.0, f64::max)
    }

    fn sample() -> GlyphStatusBarView<()> {
        glyph_status_bar(vec![
            seg("NORMAL").filled(BadgeVariant::Accent),
            seg("main").priority(2),
            seg("src/lib.rs").priority(1),
        ])
        .trailing(vec![seg("Ln 12, Col 4"), seg("UTF-8").priority(3)])
    }

    #[test]
    fn leading_and_trailing_groups_sit_at_their_edges() {
        let mut w = build(&sample());
        let size = layout_at(&mut w, 600.0, None);
        assert_eq!(size.width, 600.0);
        assert_eq!(w.segs[0].rect.x0, 0.0, "leading starts at the left edge");
        assert!(
            (w.segs[4].rect.x1 - 600.0).abs() < 1e-9,
            "trailing ends at the right edge"
        );
        assert!(w.segs[2].rect.x1 < w.segs[3].rect.x0, "groups do not meet");
        for pair in w.segs.windows(2) {
            assert!(pair[0].rect.x1 <= pair[1].rect.x0 + 1e-9, "in order");
        }
        for s in &w.segs {
            assert!(s.rect.width() >= PAD_X * 2.0);
        }
    }

    #[test]
    fn the_default_height_is_28_and_height_overrides_it() {
        let mut w = build(&sample());
        assert_eq!(layout_at(&mut w, 400.0, None).height, 28.0);
        let mut tall = build(&sample().height(40.0));
        let size = layout_at(&mut tall, 400.0, None);
        assert_eq!(size.height, 40.0);
        assert_eq!(tall.segs[1].rect.height(), 40.0);
        assert!(
            tall.segs[1].text_origin.y > 0.0,
            "text is vertically centred"
        );
    }

    #[test]
    fn a_filled_segment_paints_its_tone_block_with_contrasting_ink() {
        let mut w = build(&sample());
        let size = layout_at(&mut w, 600.0, None);
        let rec = paint(&mut w, size, None);
        let (block, ink) = tone(None, BadgeVariant::Accent);
        let r = w.segs[0].rect;
        assert!(
            rec.fills
                .iter()
                .any(|(o, s, c)| *c == block && o.x == r.x0 && s.width == r.width()),
            "the mode block is painted over the segment"
        );
        assert_ne!(block, ink);
        assert_eq!(w.segs[0].text_style(None).color, ink);
        assert_eq!(w.segs[0].text_style(None).weight, FontWeight::BOLD);
        assert_eq!(w.segs[1].text_style(None).weight, FontWeight::REGULAR);
    }

    #[test]
    fn separators_sit_between_plain_segments_and_never_beside_a_filled_one() {
        let mut w = build(&sample());
        let size = layout_at(&mut w, 600.0, None);
        // leading: [filled] main | src/lib.rs   trailing: Ln | UTF-8
        assert_eq!(w.seps.len(), 2);
        let (_, _, divider, _, _, _, _) = resolve_colors(None);
        let rec = paint(&mut w, size, None);
        let vertical: Vec<_> = rec
            .strokes
            .iter()
            .filter(|(a, b, c)| *c == divider && a.x == b.x)
            .collect();
        assert_eq!(vertical.len(), 2);
        assert!(vertical.iter().all(|(a, _, _)| a.x > w.segs[1].rect.x0
            && a.x < w.segs[2].rect.x1 + 1.0
            || a.x > w.segs[3].rect.x0 && a.x < w.segs[4].rect.x1 + 1.0));
        // Nothing between the filled block and the plain segment after it.
        assert!((w.segs[0].rect.x1 - w.segs[1].rect.x0).abs() < 1e-9);
    }

    #[test]
    fn narrowing_ellipsizes_first_then_drops_by_priority_and_never_overflows() {
        let mut full = build(&sample());
        layout_at(&mut full, 2000.0, None);
        let natural_path = full.segs[2].text_size.width;
        let natural_total: f64 = full.segs.iter().map(|s| s.rect.width()).sum();

        // A little short: everything stays, a text segment gets narrower.
        let mut w = build(&sample());
        let short = natural_total - 20.0 + full.seps.len() as f64;
        layout_at(&mut w, short, None);
        assert_eq!(visible(&w).len(), 5, "nothing dropped yet");
        assert!(right_edge(&w) <= short + 1e-6);
        let shrunk: f64 = w.segs.iter().map(|s| s.text_size.width).sum();
        let before: f64 = full.segs.iter().map(|s| s.text_size.width).sum();
        assert!(shrunk < before, "text ellipsizes first");
        let _ = natural_path;

        // Narrower still: the lowest priority goes first (priority 1), then 2.
        let mins: f64 = w.segs.iter().map(|s| s.rect.width()).sum();
        let mut order = Vec::new();
        for width in (80..=(mins as i64)).rev().step_by(10) {
            let mut n = build(&sample());
            layout_at(&mut n, width as f64, None);
            assert!(
                right_edge(&n) <= width as f64 + 1e-6,
                "never overflows at {width}"
            );
            let gone: Vec<usize> = (0..5).filter(|&i| !n.segs[i].visible).collect();
            for g in &gone {
                if !order.contains(g) {
                    order.push(*g);
                }
            }
        }
        assert_eq!(
            order.first(),
            Some(&2),
            "priority 1 (src/lib.rs) is dropped first"
        );
        assert!(
            order.iter().position(|&i| i == 2) < order.iter().position(|&i| i == 1),
            "then priority 2"
        );
        let pos = |i| order.iter().position(|&x| x == i);
        assert!(pos(1) < pos(4) || pos(4).is_none(), "priority 3 outlasts 2");
        assert!(
            !order.contains(&0) && !order.contains(&3),
            "priority 0 stays"
        );
    }

    #[test]
    fn a_bar_of_undroppable_segments_squeezes_instead_of_overflowing() {
        let view: GlyphStatusBarView<()> = glyph_status_bar(vec![
            seg("a fairly long leading segment"),
            seg("another one that is long"),
        ])
        .trailing(vec![seg("and a trailing one")]);
        let mut w = build(&view);
        layout_at(&mut w, 90.0, None);
        assert_eq!(visible(&w).len(), 3, "priority 0 is never dropped");
        assert!(right_edge(&w) <= 90.0 + 1e-6);
    }

    #[test]
    fn min_width_is_the_floor_a_text_segment_ellipsizes_to() {
        let view: GlyphStatusBarView<()> =
            glyph_status_bar(vec![seg("a long branch name here").min_width(100.0)]);
        let mut w = build(&view);
        layout_at(&mut w, 60.0, None);
        assert!(w.segs[0].visible);
        assert!(right_edge(&w) <= 60.0 + 1e-6, "still never overflows");
        layout_at(&mut w, 110.0, None);
        assert!(w.segs[0].rect.width() <= 110.0);
        assert!(w.segs[0].rect.width() >= 100.0 - 1e-6);
    }

    #[derive(Default)]
    struct Taps {
        mode: u32,
        pos: u32,
    }

    fn ptr(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button: frust_core::PointerButton::Primary,
        })
    }

    fn tap_view() -> GlyphStatusBarView<Taps> {
        glyph_status_bar(vec![
            status_segment("NORMAL").on_press(|s: &mut Taps| s.mode += 1),
            status_segment("plain"),
        ])
        .trailing(vec![
            status_segment("Ln 1").on_press(|s: &mut Taps| s.pos += 1),
        ])
    }

    fn centre(r: Rect) -> Point {
        r.center()
    }

    #[test]
    fn a_press_fires_on_up_inside_only_for_a_pressable_segment() {
        let view = tap_view();
        let mut w = build(&view);
        layout_at(&mut w, 400.0, None);
        let mut state = Taps::default();
        let size = Size::new(400.0, 28.0);
        let dispatch_with = |state: &mut Taps, w: &mut GlyphStatusBarWidget, e: &InputEvent| {
            let sa: &mut dyn Any = state;
            let mut ctx = EventCtx::new(sa, Point::ZERO, size);
            w.event(&mut ctx, e)
        };
        let on_mode = centre(w.segs[0].rect);
        let on_plain = centre(w.segs[1].rect);
        let on_pos = centre(w.segs[2].rect);

        assert_eq!(
            dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Down, on_plain)),
            EventResult::Ignored
        );
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Down, on_mode));
        assert!(w.pressed && w.captured);
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Up, on_mode));
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Down, on_pos));
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Up, on_pos));
        assert_eq!((state.mode, state.pos), (1, 1));

        // Released elsewhere, or cancelled: nothing fires.
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Down, on_mode));
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Move, on_pos));
        assert!(!w.pressed, "the wash leaves with the pointer");
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Up, on_pos));
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Down, on_mode));
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Cancel, on_mode));
        assert!(!w.captured);
        assert_eq!((state.mode, state.pos), (1, 1));
    }

    #[derive(Default)]
    struct Anchors {
        plain: u32,
        at: Vec<Rect>,
    }

    fn click(w: &mut GlyphStatusBarWidget, state: &mut Anchors, on: Point) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            let sa: &mut dyn Any = state;
            let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(400.0, 28.0));
            w.event(&mut ctx, &ptr(phase, on));
        }
    }

    #[test]
    fn on_press_at_receives_the_segment_rectangle_in_window_coordinates() {
        let view: GlyphStatusBarView<Anchors> = glyph_status_bar(vec![
            status_segment("NORMAL").on_press(|s: &mut Anchors| s.plain += 1),
            status_segment("main").on_press_at(|s: &mut Anchors, r| s.at.push(r)),
        ]);
        let mut w = build(&view);
        let size = layout_at(&mut w, 400.0, None);
        let offset = Point::new(40.0, 200.0);
        let mut ctx = PaintCtx::new(offset, size);
        w.paint(&mut ctx, &mut Recorder::default());
        let local = w.segs[1].rect;
        assert!(local.x0 > 0.0, "the second segment is offset in the bar");

        let mut state = Anchors::default();
        click(&mut w, &mut state, centre(local));
        assert_eq!(state.plain, 0);
        assert_eq!(state.at.len(), 1);
        let got = state.at[0];
        assert_eq!(got.x0, 40.0 + local.x0);
        assert_eq!(got.y0, 200.0);
        assert_eq!(got.width(), local.width());
        assert_eq!(got.height(), 28.0);
    }

    #[test]
    fn on_press_at_wins_over_on_press_in_either_order() {
        let view: GlyphStatusBarView<Anchors> = glyph_status_bar(vec![
            status_segment("first")
                .on_press(|s: &mut Anchors| s.plain += 1)
                .on_press_at(|s: &mut Anchors, r| s.at.push(r)),
            status_segment("second")
                .on_press_at(|s: &mut Anchors, r| s.at.push(r))
                .on_press(|s: &mut Anchors| s.plain += 1),
        ]);
        let mut w = build(&view);
        layout_at(&mut w, 400.0, None);
        let mut state = Anchors::default();
        for i in 0..2 {
            let on = centre(w.segs[i].rect);
            click(&mut w, &mut state, on);
        }
        assert_eq!(state.plain, 0);
        assert_eq!(state.at, vec![w.segs[0].rect, w.segs[1].rect]);
    }

    #[test]
    fn an_accessibility_click_delivers_the_window_rectangle() {
        fn logic(_: &mut Anchors) -> frust::PaddingView<Anchors> {
            frust::Padding(
                frust::EdgeInsets {
                    left: 40.0,
                    top: 200.0,
                    right: 0.0,
                    bottom: 0.0,
                },
                glyph_status_bar(vec![
                    status_segment("NORMAL"),
                    status_segment("main").on_press_at(|s: &mut Anchors, r| s.at.push(r)),
                ]),
            )
        }
        let mut root: frust_core::RenderRoot<Anchors, frust::PaddingView<Anchors>> =
            frust_core::RenderRoot::new();
        let mut state = Anchors::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 300.0), &mut tcx as &mut dyn Any);
        root.paint(
            &mut Recorder::default(),
            frust_core::FrameTime::from_nanos(0),
        );
        let (id, bounds) = root
            .semantics()
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("main"))
            .map(|(id, n)| (*id, n.bounds().expect("segment bounds")))
            .expect("a node per segment");
        assert!(bounds.x0 > 40.0);
        assert_eq!(bounds.y0, 200.0);

        root.perform_accessibility_action(&mut state, id, Action::Click);
        assert_eq!(
            state.at,
            vec![Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y1)]
        );
        assert_eq!(state.at[0].height(), 28.0);
    }

    #[test]
    fn a_rebuild_that_shifts_the_segments_drops_an_armed_press() {
        let before = tap_view();
        // One more (pressable) leading segment: index 2 now names it.
        let after = glyph_status_bar(vec![
            status_segment("NORMAL").on_press(|s: &mut Taps| s.mode += 1),
            status_segment("plain"),
            status_segment("new").on_press(|s: &mut Taps| s.mode += 1),
        ])
        .trailing(vec![
            status_segment("Ln 1").on_press(|s: &mut Taps| s.pos += 1),
        ]);
        let mut w = build(&before);
        layout_at(&mut w, 400.0, None);
        let on_pos = centre(w.segs[2].rect);
        let mut state = Taps::default();
        let size = Size::new(400.0, 28.0);
        let dispatch_with = |state: &mut Taps, w: &mut GlyphStatusBarWidget, e: &InputEvent| {
            let sa: &mut dyn Any = state;
            let mut ctx = EventCtx::new(sa, Point::ZERO, size);
            w.event(&mut ctx, e)
        };

        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Down, on_pos));
        assert_eq!(w.armed, Some(2), "the press armed the trailing segment");
        let mut counter = 0u64;
        View::<Taps>::rebuild(&after, &before, &mut w, &mut BuildCtx::new(&mut counter));
        layout_at(&mut w, 400.0, None);
        assert!(w.armed.is_none() && !w.pressed && !w.captured);
        dispatch_with(&mut state, &mut w, &ptr(PointerPhase::Up, on_pos));
        assert_eq!((state.mode, state.pos), (0, 0), "the release fires nothing");
    }

    #[test]
    fn hovering_a_pressable_segment_tracks_it_and_washes_it() {
        fn logic(_: &mut Taps) -> GlyphStatusBarView<Taps> {
            tap_view()
        }
        let mut root: frust_core::RenderRoot<Taps, GlyphStatusBarView<Taps>> =
            frust_core::RenderRoot::new();
        let mut state = Taps::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 100.0), &mut tcx as &mut dyn Any);
        let washes = |root: &mut frust_core::RenderRoot<Taps, GlyphStatusBarView<Taps>>| {
            let mut rec = Recorder::default();
            root.paint(&mut rec, frust_core::FrameTime::from_nanos(0));
            rec.fills
                .iter()
                .filter(|(_, _, c)| c.components[3] > 0.0 && c.components[3] < 0.2)
                .count()
        };
        assert_eq!(washes(&mut root), 0, "idle: no wash");

        // A plain segment takes no hover wash; a pressable one does.
        root.event(&mut state, &ptr(PointerPhase::Move, Point::new(70.0, 14.0)));
        let plain = washes(&mut root);
        root.event(&mut state, &ptr(PointerPhase::Move, Point::new(20.0, 14.0)));
        assert_eq!(washes(&mut root), plain + 1, "a wash over NORMAL");
    }

    #[test]
    fn a_child_view_takes_the_press_before_the_segment_around_it() {
        use crate::test_support::{ProbeHits, probe};
        let hits = Rc::new(ProbeHits::default());
        let view: GlyphStatusBarView<Taps> =
            glyph_status_bar(vec![status_view(probe(30.0, 16.0, &hits))]).trailing(vec![
                status_segment("x").on_press(|s: &mut Taps| s.pos += 1),
            ]);
        let mut w = build(&view);
        layout_at(&mut w, 300.0, None);
        let pod = w.segs[0].view.as_ref().unwrap();
        let on_view = Point::new(
            pod.origin().x + pod.size().width / 2.0,
            pod.origin().y + pod.size().height / 2.0,
        );
        let mut state = Taps::default();
        let sa: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(300.0, 28.0));
        w.event(&mut ctx, &ptr(PointerPhase::Down, on_view));
        w.event(&mut ctx, &ptr(PointerPhase::Up, on_view));
        assert_eq!((hits.downs.get(), hits.taps.get()), (1, 1));
        assert!(!w.captured);
        assert_eq!(state.pos, 0);
    }

    #[test]
    fn a_leading_view_sits_before_the_text() {
        let view: GlyphStatusBarView<()> = glyph_status_bar(vec![
            status_segment("main").leading(SizedBox::<()>(Some(8.0), Some(8.0))),
        ]);
        let mut w = build(&view);
        layout_at(&mut w, 300.0, None);
        let lead = w.segs[0].leading.as_ref().unwrap();
        assert_eq!(lead.origin().x, PAD_X);
        assert_eq!(w.segs[0].text_origin.x, PAD_X + 8.0 + LEAD_GAP);
        assert_eq!(lead.origin().y, (28.0 - 8.0) / 2.0);
    }

    #[test]
    fn rebuild_follows_segment_changes() {
        let a = sample();
        let b: GlyphStatusBarView<()> = glyph_status_bar(vec![
            seg("INSERT").filled(BadgeVariant::Success),
            seg("main"),
        ]);
        let mut w = build(&a);
        layout_at(&mut w, 600.0, None);
        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&b, &a, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.segs.len(), 2);
        assert_eq!(w.segs[0].filled, Some(BadgeVariant::Success));
        layout_at(&mut w, 600.0, None);
        assert_eq!(visible(&w), vec![0, 1]);
        // And back up.
        View::<()>::rebuild(&a, &b, &mut w, &mut BuildCtx::new(&mut counter));
        assert_eq!(w.segs.len(), 5);
        assert_eq!(w.lead_count, 3);
    }

    #[test]
    fn the_background_follows_the_theme_unless_filled() {
        let (themed_bg, ..) = resolve_colors(None);
        let mut w = build(&sample());
        let rec = paint(&mut w, Size::new(600.0, 28.0), None);
        assert_eq!(rec.fills[0].2, themed_bg, "unset: the theme surface");
    }

    #[test]
    fn a_fill_overrides_the_background_colour() {
        let custom = Color::from_rgb8(0x20, 0x24, 0x2e);
        let view = glyph_status_bar(vec![seg("main")]).fill(custom);
        let mut w = build(&view);
        let rec = paint(&mut w, Size::new(600.0, 28.0), None);
        assert_eq!(rec.fills[0].2, custom, "the bar fill is the override");
    }

    #[test]
    fn rebuild_reacts_to_a_fill_change() {
        let plain = glyph_status_bar(vec![seg("main")]);
        let filled = glyph_status_bar(vec![seg("main")]).fill(Color::from_rgb8(0x20, 0x24, 0x2e));
        let mut w = build(&plain);
        layout_at(&mut w, 600.0, None);
        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&filled, &plain, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(flags.contains(ChangeFlags::PAINT));
        assert!(!flags.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.fill, Some(Color::from_rgb8(0x20, 0x24, 0x2e)));
    }

    #[test]
    fn the_hairline_is_drawn_on_top_unless_turned_off() {
        let (_, _, divider, _, _, _, _) = resolve_colors(None);
        let mut with = build(&sample());
        let size = layout_at(&mut with, 400.0, None);
        let rec = paint(&mut with, size, None);
        let line = rec
            .strokes
            .iter()
            .find(|(a, b, c)| *c == divider && a.y == b.y)
            .expect("hairline painted by default");
        assert!(line.0.y < 1.0);
        let mut without = build(&sample().divider(false));
        layout_at(&mut without, 400.0, None);
        let rec = paint(&mut without, size, None);
        assert!(rec.strokes.iter().all(|(a, b, _)| a.y != b.y));
    }

    #[test]
    fn a_non_baseline_theme_recolours_the_block_and_the_text() {
        let sentinel = Color::from_rgb8(0x12, 0x34, 0x56);
        let mut theme = crate::baseline();
        theme.light.primary = sentinel;
        theme.dark.primary = sentinel;
        let mut w = build(&sample());
        let size = layout_at(&mut w, 600.0, Some(&theme));
        let rec = paint(&mut w, size, Some(&theme));
        assert!(rec.fills.iter().any(|(_, _, c)| *c == sentinel));
        let (unthemed_block, _) = tone(None, BadgeVariant::Accent);
        assert!(rec.fills.iter().all(|(_, _, c)| *c != unthemed_block));
        assert_eq!(
            w.segs[1].text_style(Some(&theme)).family,
            theme.monospace_family()
        );
    }

    #[test]
    fn semantics_is_a_toolbar_of_labels_and_buttons() {
        fn logic(_: &mut Taps) -> GlyphStatusBarView<Taps> {
            tap_view()
        }
        let mut root: frust_core::RenderRoot<Taps, GlyphStatusBarView<Taps>> =
            frust_core::RenderRoot::new();
        let mut state = Taps::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(400.0, 100.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let find = |label: &str| {
            update
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .map(|(_, n)| n)
        };
        let mode = find("NORMAL").expect("a node per segment");
        assert_eq!(mode.role(), Role::Button);
        assert!(mode.supports_action(Action::Click));
        assert_eq!(find("plain").expect("plain").role(), Role::Label);
        assert_eq!(find("Ln 1").expect("pos").role(), Role::Button);
        let bar = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Toolbar)
            .expect("the bar is a toolbar")
            .1
            .clone();
        assert!(bar.children().len() >= 3);
    }
}
