//! [`glyph_list_row`]/[`GlyphListRowView`]: one Glyph list row with view slots,
//! laid out left to right as leading view | title/sub | meta | trailing view |
//! selected mark | chevron. The app composes rows in a column or scroll view;
//! [`super::list`]'s data-only `glyph_list` cannot hold a view.
//!
//! It reuses the list's metrics, type, colours, hairline, pressed wash, row
//! height and selected mark (shared from [`super::list`]), minus the container
//! border. Layout: the leading view is centred in the list's 32px box (a wider
//! view widens it); the title and sub take the remaining width, one ellipsized
//! line each; the row is as tall as its tallest part plus the list's padding.
//! The hairline sits inside the bottom edge unless
//! [`GlyphListRowView::divider`] is off. The row's own surface is set by
//! [`GlyphRowFill`], a corner radius and [`GlyphRowSelected`].
//!
//! Match highlight: [`GlyphListRowView::matches`] draws byte ranges of the
//! title in the accent ink (`primary`), as the command palette draws its
//! labels' matches.
//!
//! Input: the slots see a pointer first (trailing, then leading), so a press
//! that a slot's interactive child handles never arms the row, and a gesture a
//! slot captured keeps its events wherever the pointer goes. Otherwise
//! [`GlyphListRowView::on_press`] fires on a release inside the row, and
//! `Cancel` clears the wash. A row with neither `on_press` nor `on_long_press`
//! takes no presses.
//!
//! Context gestures, both opt-in: with [`GlyphListRowView::on_long_press`], a
//! primary press held for `LONG_PRESS_MS` without moving past `TOUCH_SLOP` or
//! leaving the row fires it once, from the `Housekeeping` pass (never from
//! paint), and the release that follows fires no `on_press`. With
//! [`GlyphListRowView::on_secondary_tap`], a secondary (right) button down and
//! up inside the row fires it without arming a press or capturing. Only the
//! `Up` of the same press fires it: the row records the root's pointer-press
//! sequence (`EventCtx::pointer_press_seq`) on the `Down`, and any newer
//! pointer `Down` anywhere invalidates that record, so a press released
//! outside the row (an `Up` the row never sees) fires nothing later. Neither
//! gesture adds a semantics action, so an app that opens a menu from them must
//! offer it another way too.
//!
//! Semantics: one node labelled by the title, with the sub as its description
//! and the selected state when selectable; a `Button` with a click action when
//! the row has `on_press`, else a `ListItem`. Slot views keep their own nodes
//! as its children.

use std::ops::Range;
use std::rc::Rc;

use frust::authoring::text::{TextContext, TextLayout, TextOverflow, TextSpan, TextStyle};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedArgCallback,
    ErasedCallback, EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx, PaintScene,
    PointerEvent, PointerPhase, Role, SemanticsCtx, View, Widget,
};
use frust::{SecondaryTapDetails, Theme};
use kurbo::{Point, Rect, Size, Vec2};
use peniko::Color;

use crate::badge::LayoutGuard;
use crate::list::{
    CHEVRON_GAP, DIVIDER_WIDTH, GLYPH_BOX, GLYPH_GAP, GlyphLabel, INTRINSIC_WIDTH,
    PRESS_WASH_ALPHA, ROW_PAD_X, ROW_PAD_Y, SELECTED_TINT_ALPHA, TEXT_COL_MIN, TITLE_SUB_GAP,
    marks_width, meta_style, paint_marks, resolve_colors, resolve_press_base, sub_style,
    title_style, with_alpha,
};
use crate::press::{LongPress, SecondaryPress, presses, secondary};
use crate::slot::reconcile_view_slot;

/// A view-held, typed row-press callback (erased on build).
type OnPress<State> = Rc<dyn Fn(&mut State)>;

/// A view-held, typed secondary-tap callback (erased on build).
type OnSecondaryTap<State> = Rc<dyn Fn(&mut State, SecondaryTapDetails)>;

/// Erase a typed secondary-tap callback into the widget's arg-callback form.
fn erase_secondary_tap<State: 'static>(
    f: &OnSecondaryTap<State>,
) -> ErasedArgCallback<SecondaryTapDetails> {
    let f = Rc::clone(f);
    Box::new(move |ctx: &mut EventCtx, d: SecondaryTapDetails| {
        f(ctx.state_mut::<State>(), d);
    })
}

/// What a [`GlyphListRowView`] paints behind its content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GlyphRowFill {
    /// The list's surface colour (`surface_container`).
    #[default]
    Surface,
    /// No background: whatever is behind the row shows through.
    None,
}

/// How a [`GlyphListRowView`] shows that it is selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GlyphRowSelected {
    /// The accent check mark before the chevron. Its width is reserved on every
    /// selectable row, so toggling the selection never re-wraps the title.
    #[default]
    Check,
    /// A raised surface fill (`surface_container_high`) and no check.
    Filled,
    /// A faint `primary` wash, the title in `primary`, and no check.
    Tinted,
}

/// The most match ranges a title keeps: each adds at most two spans, and a
/// rich layout takes no more than `u16::MAX` of them.
const MAX_MATCH_RANGES: usize = (u16::MAX as usize - 1) / 2;

/// `ranges` made safe for `text`: empty, reversed and out-of-range ranges are
/// dropped, the rest clamped to the text, widened to char boundaries, sorted
/// and merged (the command palette's rule).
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
    merged.truncate(MAX_MATCH_RANGES);
    merged
}

/// The row's title run: plain, or with match ranges in the emphasis ink. Both
/// keep to one ellipsized line.
enum Title {
    Plain(GlyphLabel),
    Matched(MatchedTitle),
}

impl Title {
    fn new(content: &str, matches: &[Range<usize>]) -> Self {
        let emphasis = sanitize_ranges(content, matches);
        if emphasis.is_empty() {
            Title::Plain(GlyphLabel::single_line(content))
        } else {
            Title::Matched(MatchedTitle {
                content: content.to_string(),
                emphasis,
                layout: None,
                guard: LayoutGuard::default(),
                emphasis_ink: None,
            })
        }
    }

    /// Shape the title in `style`, any match ranges in `emphasis`'s colour.
    fn layout(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        emphasis: Color,
        max_width: Option<f32>,
    ) -> Size {
        match self {
            Title::Plain(label) => label.layout(ctx, style, max_width),
            Title::Matched(title) => title.layout(ctx, style, emphasis, max_width),
        }
    }

    fn paint(&self, origin: Point, scene: &mut dyn PaintScene) {
        match self {
            Title::Plain(label) => label.paint(origin, scene),
            Title::Matched(title) => {
                if let Some(layout) = &title.layout {
                    for run in layout.to_scene_runs(origin) {
                        scene.draw_glyph_run(run);
                    }
                }
            }
        }
    }
}

/// A title with a non-empty set of sanitized match ranges.
struct MatchedTitle {
    content: String,
    emphasis: Vec<Range<usize>>,
    layout: Option<TextLayout>,
    guard: LayoutGuard,
    emphasis_ink: Option<Color>,
}

impl MatchedTitle {
    fn layout(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        emphasis: Color,
        max_width: Option<f32>,
    ) -> Size {
        if let Some(cached) = &self.layout
            && self.guard.matches(style, max_width)
            && self.emphasis_ink == Some(emphasis)
        {
            return cached.size();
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
        if at < self.content.len() {
            spans.push(TextSpan::new(&self.content[at..], style));
        }
        let laid = ctx.text_context::<TextContext>().layout_rich_bounded(
            &spans,
            max_width,
            Some(1),
            TextOverflow::Ellipsis,
        );
        let size = laid.size();
        self.layout = Some(laid);
        self.guard.record(style, max_width, stamp);
        self.emphasis_ink = Some(emphasis);
        size
    }
}

/// A declarative Glyph list row with view slots. See the [module docs](self).
pub struct GlyphListRowView<State: 'static> {
    title: String,
    matches: Vec<Range<usize>>,
    sub: Option<String>,
    meta: Option<String>,
    leading: Option<AnyView<State>>,
    trailing: Option<AnyView<State>>,
    chevron: bool,
    selected: Option<bool>,
    divider: bool,
    fill: GlyphRowFill,
    corner_radius: f64,
    selected_style: GlyphRowSelected,
    on_press: Option<OnPress<State>>,
    on_long_press: Option<OnPress<State>>,
    on_secondary_tap: Option<OnSecondaryTap<State>>,
}

/// Create a Glyph list row titled `title`. Chain the slot and text builders,
/// and [`GlyphListRowView::on_press`] to make it interactive.
pub fn glyph_list_row<State: 'static>(title: impl Into<String>) -> GlyphListRowView<State> {
    GlyphListRowView {
        title: title.into(),
        matches: Vec::new(),
        sub: None,
        meta: None,
        leading: None,
        trailing: None,
        chevron: false,
        selected: None,
        divider: true,
        fill: GlyphRowFill::default(),
        corner_radius: 0.0,
        selected_style: GlyphRowSelected::default(),
        on_press: None,
        on_long_press: None,
        on_secondary_tap: None,
    }
}

impl<State: 'static> GlyphListRowView<State> {
    /// Put `view` in the leading slot, centred in the list's leading box.
    pub fn leading(mut self, view: impl View<State>) -> Self {
        self.leading = Some(AnyView::new(view));
        self
    }

    /// Draw these byte ranges of the title in the accent ink (`primary`), such
    /// as the parts that matched a search. A range is clamped to the title and
    /// widened to char boundaries, overlapping ranges are merged, and empty,
    /// reversed or out-of-range ones are ignored. The title keeps its one
    /// ellipsized line. A [`Tinted`](GlyphRowSelected::Tinted) selected row
    /// already draws its whole title in that ink, so matches do not stand out
    /// there.
    pub fn matches(mut self, matches: impl Into<Vec<Range<usize>>>) -> Self {
        self.matches = matches.into();
        self
    }

    /// Add a sub-title line under the title.
    #[allow(clippy::should_implement_trait)] // `.sub(..)` is a builder, not arithmetic
    pub fn sub(mut self, sub: impl Into<String>) -> Self {
        self.sub = Some(sub.into());
        self
    }

    /// Add right-aligned meta text, left of the trailing slot.
    pub fn meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    /// Put `view` in the trailing slot: after meta, before the selected mark
    /// and the chevron.
    pub fn trailing(mut self, view: impl View<State>) -> Self {
        self.trailing = Some(AnyView::new(view));
        self
    }

    /// Show (or hide) the trailing chevron.
    pub fn chevron(mut self, chevron: bool) -> Self {
        self.chevron = chevron;
        self
    }

    /// Make the row selectable and set whether it is selected. A selected row
    /// shows it as [`selected_style`](Self::selected_style) says: by default
    /// with the accent check mark before the chevron.
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = Some(on);
        self
    }

    /// Fire `on_press(state)` on a release inside the row that no slot child
    /// took (fire-on-up-inside). The row never mutates itself.
    pub fn on_press<F: Fn(&mut State) + 'static>(mut self, on_press: F) -> Self {
        self.on_press = Some(Rc::new(on_press));
        self
    }

    /// Fire `on_long_press(state)` once when a primary press inside the row
    /// that no slot child took is held for
    /// [`LONG_PRESS_MS`](frust::input::LONG_PRESS_MS) without moving past
    /// [`TOUCH_SLOP`](frust::input::TOUCH_SLOP) or leaving the row; the
    /// release that follows fires no `on_press`. Delivered on the
    /// `Housekeeping` pass, never from paint. A row with only this handler
    /// still takes the press.
    ///
    /// No accessibility action is added: a screen-reader user needs the app
    /// to offer the same menu another way.
    pub fn on_long_press<F: Fn(&mut State) + 'static>(mut self, on_long_press: F) -> Self {
        self.on_long_press = Some(Rc::new(on_long_press));
        self
    }

    /// Fire `on_secondary_tap(state, details)` when a secondary (right) button
    /// goes down and comes up inside the row, as one press.
    /// `details.local_position` is the `Up`'s position in the row's own
    /// coordinates and `details.modifiers` the modifiers held at the `Up`, so
    /// an app can open a context menu at the click. It arms no press,
    /// opens no pointer capture and fires no `on_press`. A record fires only
    /// for the `Up` of the same press: any newer pointer `Down` anywhere
    /// invalidates it, so a press released outside the row never fires.
    ///
    /// No accessibility action is added: a screen-reader user needs the app
    /// to offer the same menu another way.
    pub fn on_secondary_tap<F: Fn(&mut State, SecondaryTapDetails) + 'static>(
        mut self,
        on_secondary_tap: F,
    ) -> Self {
        self.on_secondary_tap = Some(Rc::new(on_secondary_tap));
        self
    }

    /// Draw (or omit) the list's hairline under the row. Default `true`.
    pub fn divider(mut self, divider: bool) -> Self {
        self.divider = divider;
        self
    }

    /// Set what the row paints behind its content. Default
    /// [`GlyphRowFill::Surface`].
    pub fn fill(mut self, fill: GlyphRowFill) -> Self {
        self.fill = fill;
        self
    }

    /// Round the corners of the background, the pressed wash and the selected
    /// fill, in logical px. Default `0.0` (square). Clamped to half the row's
    /// height; a negative or non-finite radius counts as `0.0`.
    pub fn corner_radius(mut self, radius: f64) -> Self {
        self.corner_radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Set how a selected row shows it. Default [`GlyphRowSelected::Check`].
    /// Only a row made selectable with [`selected`](Self::selected) is
    /// affected. [`Filled`](GlyphRowSelected::Filled) and
    /// [`Tinted`](GlyphRowSelected::Tinted) reserve no width for the check.
    pub fn selected_style(mut self, style: GlyphRowSelected) -> Self {
        self.selected_style = style;
        self
    }
}

/// The retained widget for a [`GlyphListRowView`].
pub struct GlyphListRowWidget {
    title: Title,
    title_text: String,
    title_size: Size,
    sub: Option<GlyphLabel>,
    sub_text: Option<String>,
    sub_size: Size,
    meta: Option<GlyphLabel>,
    meta_size: Size,
    leading: Option<ChildPod>,
    trailing: Option<ChildPod>,
    chevron: bool,
    selected: Option<bool>,
    divider: bool,
    fill: GlyphRowFill,
    corner_radius: f64,
    selected_style: GlyphRowSelected,
    on_press: Option<ErasedCallback>,
    on_long_press: Option<ErasedCallback>,
    on_secondary_tap: Option<ErasedArgCallback<SecondaryTapDetails>>,
    /// Whether the wash shows (armed and the pointer still inside).
    pressed: bool,
    /// Whether the row holds the active gesture.
    captured: bool,
    /// The long-press timer of the captured press (armed only with
    /// `on_long_press`).
    long_press: LongPress<()>,
    /// A secondary button that went down inside, awaiting its `Up`.
    secondary_press: SecondaryPress<()>,
    /// The row's size from the last layout (hit-testing).
    size: Size,
    /// The text column's local x and wrap width from the last layout.
    text_x: f64,
    text_max: f64,
    /// The meta run's local x from the last layout.
    meta_x: f64,
}

impl<State: 'static> View<State> for GlyphListRowView<State> {
    type Element = GlyphListRowWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphListRowWidget {
        GlyphListRowWidget {
            title: Title::new(&self.title, &self.matches),
            title_text: self.title.clone(),
            title_size: Size::ZERO,
            sub: self.sub.as_ref().map(GlyphLabel::single_line),
            sub_text: self.sub.clone(),
            sub_size: Size::ZERO,
            meta: self.meta.as_ref().map(GlyphLabel::new),
            meta_size: Size::ZERO,
            leading: self
                .leading
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            trailing: self
                .trailing
                .as_ref()
                .map(|v| frust::authoring::build_child(v, ctx)),
            chevron: self.chevron,
            selected: self.selected,
            divider: self.divider,
            fill: self.fill,
            corner_radius: self.corner_radius,
            selected_style: self.selected_style,
            on_press: self.on_press.as_ref().map(frust::authoring::erase_callback),
            on_long_press: self
                .on_long_press
                .as_ref()
                .map(frust::authoring::erase_callback),
            on_secondary_tap: self.on_secondary_tap.as_ref().map(erase_secondary_tap),
            pressed: false,
            captured: false,
            long_press: LongPress::default(),
            secondary_press: SecondaryPress::default(),
            size: Size::ZERO,
            text_x: 0.0,
            text_max: 0.0,
            meta_x: 0.0,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphListRowWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.title != self.title || prev.matches != self.matches {
            element.title = Title::new(&self.title, &self.matches);
            element.title_text = self.title.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.sub != self.sub {
            element.sub = self.sub.as_ref().map(GlyphLabel::single_line);
            element.sub_text = self.sub.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.meta != self.meta {
            element.meta = self.meta.as_ref().map(GlyphLabel::new);
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.chevron != self.chevron
            || prev.selected != self.selected
            || prev.selected_style != self.selected_style
            || prev.divider != self.divider
        {
            element.chevron = self.chevron;
            element.selected = self.selected;
            element.selected_style = self.selected_style;
            element.divider = self.divider;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.fill != self.fill || prev.corner_radius != self.corner_radius {
            element.fill = self.fill;
            element.corner_radius = self.corner_radius;
            flags |= ChangeFlags::PAINT;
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
        // Losing every press handler mid-gesture drops the armed press with it.
        if self.on_press.is_none() && self.on_long_press.is_none() && element.captured {
            element.captured = false;
            element.pressed = false;
            flags |= ChangeFlags::PAINT;
        }
        if self.on_long_press.is_none() {
            element.long_press.cancel();
        }
        if self.on_secondary_tap.is_none() {
            element.secondary_press.cancel();
        }
        // A cheap closure swap, so the newest app state is captured.
        element.on_press = self.on_press.as_ref().map(frust::authoring::erase_callback);
        element.on_long_press = self
            .on_long_press
            .as_ref()
            .map(frust::authoring::erase_callback);
        element.on_secondary_tap = self.on_secondary_tap.as_ref().map(erase_secondary_tap);
        flags
    }

    fn teardown(&self, element: &mut GlyphListRowWidget, ctx: &mut BuildCtx<'_>) {
        if let (Some(v), Some(p)) = (&self.leading, element.leading.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (&self.trailing, element.trailing.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
    }
}

impl GlyphListRowWidget {
    /// Whether local `pos` falls inside the row.
    fn contains(&self, pos: Point) -> bool {
        Rect::from_origin_size(Point::ORIGIN, self.size).contains(pos)
    }

    /// Offer `event` to the slot views, trailing first (it sits on top of the
    /// row's own press target), then leading. A gesture a slot captured goes
    /// to that slot alone, wherever the pointer is (the rule `route_event`
    /// documents).
    fn route_to_slots(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if !event.is_broadcast()
            && !event.is_focus_routed()
            && let Some(pod) = [self.trailing.as_mut(), self.leading.as_mut()]
                .into_iter()
                .flatten()
                .find(|pod| pod.is_active())
        {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        for pod in [self.trailing.as_mut(), self.leading.as_mut()]
            .into_iter()
            .flatten()
        {
            if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                return EventResult::Handled;
            }
        }
        EventResult::Ignored
    }

    /// A secondary-button `Down`/`Up` pair of one press inside the row fires
    /// `on_secondary_tap`; without the handler it is ignored, as before. A
    /// record whose press a newer `Down` anywhere outdated is dropped by the
    /// next secondary `Up` that reaches the row, which it leaves unhandled.
    fn secondary_pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        if self.on_secondary_tap.is_none() {
            return EventResult::Ignored;
        }
        let seq = ctx.pointer_press_seq();
        let modifiers = ctx.modifiers();
        match p.phase {
            PointerPhase::Down => {
                self.secondary_press
                    .down(self.contains(p.position).then_some(()), seq);
                if self.secondary_press.armed() {
                    EventResult::Handled
                } else {
                    EventResult::Ignored
                }
            }
            PointerPhase::Up => {
                if !self.secondary_press.armed_for(seq) {
                    self.secondary_press.cancel();
                    return EventResult::Ignored;
                }
                if self
                    .secondary_press
                    .up(self.contains(p.position).then_some(()), seq)
                    .is_some()
                    && let Some(cb) = self.on_secondary_tap.as_mut()
                {
                    cb(ctx, SecondaryTapDetails::new(p.position, modifiers));
                }
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                self.secondary_press.cancel();
                EventResult::Ignored
            }
            PointerPhase::Move => EventResult::Ignored,
        }
    }

    /// The selection the trailing marks show: only the check style has one.
    fn mark(&self) -> Option<bool> {
        match self.selected_style {
            GlyphRowSelected::Check => self.selected,
            GlyphRowSelected::Filled | GlyphRowSelected::Tinted => None,
        }
    }

    /// Whether the row is selected and shown in `style`.
    fn selected_as(&self, style: GlyphRowSelected) -> bool {
        self.selected == Some(true) && self.selected_style == style
    }

    /// The text column's height: title over the optional sub.
    fn text_col_h(&self) -> f64 {
        if self.sub.is_some() {
            self.title_size.height + TITLE_SUB_GAP + self.sub_size.height
        } else {
            self.title_size.height
        }
    }
}

impl Widget for GlyphListRowWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve every style up front so the immutable theme borrow ends
        // before the `&mut ctx` shaping calls below.
        let theme = Theme::from_layout_ctx(ctx);
        let (_, _, _, _, accent, title_c, muted_c) = resolve_colors(theme);
        // Text colour is baked at layout, so the tinted title is chosen here.
        let title_c = if self.selected_as(GlyphRowSelected::Tinted) {
            accent
        } else {
            title_c
        };
        let title_style = title_style(theme, title_c);
        let sub_style = sub_style(theme, muted_c);
        let meta_style = meta_style(theme, muted_c);

        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            INTRINSIC_WIDTH
        };
        let inner_w = (width - ROW_PAD_X * 2.0).max(0.0);

        // Leading slot: the list's box, widened by a wider view.
        let leading_bc = BoxConstraints::loose(Size::new(inner_w / 2.0, f64::INFINITY));
        let leading_size = self
            .leading
            .as_mut()
            .map(|p| p.layout_child(ctx, &leading_bc));
        let leading_box_w = leading_size.map(|s| s.width.max(GLYPH_BOX));
        self.text_x = match leading_box_w {
            Some(w) => ROW_PAD_X + w + GLYPH_GAP,
            None => ROW_PAD_X,
        };

        // Right to left: marks, trailing view, meta — each with its gap.
        let marks_w = marks_width(self.chevron, self.mark());
        let meta_w = match self.meta.as_mut() {
            Some(meta) => {
                self.meta_size = meta.layout(ctx, &meta_style, None);
                self.meta_size.width + CHEVRON_GAP
            }
            None => {
                self.meta_size = Size::ZERO;
                0.0
            }
        };
        let trailing_max =
            (width - self.text_x - ROW_PAD_X - marks_w - meta_w - TEXT_COL_MIN).max(0.0);
        let trailing_bc = BoxConstraints::loose(Size::new(trailing_max, f64::INFINITY));
        let trailing_size = self
            .trailing
            .as_mut()
            .map(|p| p.layout_child(ctx, &trailing_bc));
        let trailing_w = trailing_size.map_or(0.0, |s| s.width + CHEVRON_GAP);

        // The title column takes what is left, one ellipsized line each.
        self.text_max =
            (width - self.text_x - ROW_PAD_X - marks_w - meta_w - trailing_w).max(TEXT_COL_MIN);
        let text_max = Some(self.text_max as f32);
        self.title_size = self.title.layout(ctx, &title_style, accent, text_max);
        self.sub_size = match self.sub.as_mut() {
            Some(sub) => sub.layout(ctx, &sub_style, text_max),
            None => Size::ZERO,
        };

        // The list's row-height rule, grown by a taller slot view.
        let content_h = self
            .text_col_h()
            .max(GLYPH_BOX)
            .max(leading_size.map_or(0.0, |s| s.height))
            .max(trailing_size.map_or(0.0, |s| s.height));
        let size = bc.constrain(Size::new(width, content_h + ROW_PAD_Y * 2.0));
        self.size = size;

        // Place the slots, each vertically centred on the row.
        if let (Some(p), Some(s), Some(box_w)) =
            (self.leading.as_mut(), leading_size, leading_box_w)
        {
            p.set_origin(Point::new(
                ROW_PAD_X + (box_w - s.width) / 2.0,
                (size.height - s.height) / 2.0,
            ));
        }
        let trailing_right = size.width - ROW_PAD_X - marks_w;
        if let (Some(p), Some(s)) = (self.trailing.as_mut(), trailing_size) {
            p.set_origin(Point::new(
                trailing_right - s.width,
                (size.height - s.height) / 2.0,
            ));
        }
        self.meta_x = trailing_right - trailing_w - self.meta_size.width;
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (bg, _, divider, raised, accent, _, muted_c) = resolve_colors(theme);
        let press_base = resolve_press_base(theme);
        let o = ctx.origin();
        let size = ctx.size();
        // Time a held press; a fired one is only queued here, never run.
        self.long_press.advance(ctx);

        // The background, selected fill and pressed wash share one shape.
        let radius = self.corner_radius.min(size.height / 2.0);
        let surface = |scene: &mut dyn PaintScene, color| {
            if radius > 0.0 {
                scene.fill_rounded_rect(o, size, radius, color);
            } else {
                scene.fill_rect(o, size, color);
            }
        };
        if self.fill == GlyphRowFill::Surface {
            surface(scene, bg);
        }
        if self.selected_as(GlyphRowSelected::Filled) {
            surface(scene, raised);
        } else if self.selected_as(GlyphRowSelected::Tinted) {
            surface(scene, with_alpha(accent, SELECTED_TINT_ALPHA));
        }
        if self.pressed && !self.long_press.fired() {
            surface(scene, with_alpha(press_base, PRESS_WASH_ALPHA));
        }

        if let Some(p) = self.leading.as_mut() {
            p.paint_child(ctx, scene);
        }

        let text_top = (size.height - self.text_col_h()) / 2.0;
        self.title
            .paint(o + Vec2::new(self.text_x, text_top), scene);
        if let Some(sub) = &self.sub {
            let sub_y = text_top + self.title_size.height + TITLE_SUB_GAP;
            sub.paint(o + Vec2::new(self.text_x, sub_y), scene);
        }
        if let Some(meta) = &self.meta {
            let my = (size.height - self.meta_size.height) / 2.0;
            meta.paint(o + Vec2::new(self.meta_x, my), scene);
        }

        if let Some(p) = self.trailing.as_mut() {
            p.paint_child(ctx, scene);
        }
        paint_marks(
            scene,
            o,
            0.0,
            size.height,
            size.width - ROW_PAD_X,
            self.chevron,
            self.mark(),
            muted_c,
            accent,
        );

        if self.divider {
            let y = o.y + size.height - DIVIDER_WIDTH / 2.0;
            scene.stroke_line(
                Point::new(o.x, y),
                Point::new(o.x + size.width, y),
                DIVIDER_WIDTH,
                divider,
            );
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if matches!(event, InputEvent::Housekeeping)
            && self.long_press.take_due().is_some()
            && let Some(cb) = self.on_long_press.as_mut()
        {
            // A long-press paint queued: the only place its callback runs.
            cb(ctx);
            ctx.request_redraw();
        }
        let InputEvent::Pointer(p) = event else {
            // Broadcasts and focus-routed events belong to the slots.
            return self.route_to_slots(ctx, event);
        };
        if self.captured {
            if matches!(p.phase, PointerPhase::Down | PointerPhase::Up) && !presses(p) {
                // A chorded non-primary button: a secondary Down or Up ends the
                // held primary press as cancelled and fires nothing; the
                // middle button is ignored.
                if secondary(p) {
                    self.captured = false;
                    self.pressed = false;
                    self.long_press.cancel();
                    self.secondary_press.cancel();
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                return EventResult::Ignored;
            }
            return match p.phase {
                PointerPhase::Down => EventResult::Handled,
                PointerPhase::Move => {
                    // The wash follows the pointer in and out of the row.
                    let inside = self.contains(p.position);
                    if inside {
                        self.long_press.track(p.position);
                    } else {
                        self.long_press.disarm();
                    }
                    if inside != self.pressed {
                        self.pressed = inside;
                        ctx.request_redraw();
                    }
                    EventResult::Handled
                }
                PointerPhase::Up => {
                    self.captured = false;
                    self.pressed = false;
                    let fired = self.long_press.release();
                    if !fired
                        && self.contains(p.position)
                        && let Some(cb) = self.on_press.as_mut()
                    {
                        cb(ctx);
                    }
                    ctx.request_redraw();
                    EventResult::Handled
                }
                PointerPhase::Cancel => {
                    self.captured = false;
                    self.pressed = false;
                    self.long_press.cancel();
                    ctx.request_redraw();
                    EventResult::Handled
                }
            };
        }
        // A slot's own interactive child (or its live gesture) comes first.
        if self.route_to_slots(ctx, event) == EventResult::Handled {
            return EventResult::Handled;
        }
        if secondary(p) && p.phase != PointerPhase::Move {
            return self.secondary_pointer(ctx, p);
        }
        if p.phase == PointerPhase::Down
            && presses(p)
            && (self.on_press.is_some() || self.on_long_press.is_some())
            && self.contains(p.position)
        {
            self.pressed = true;
            self.captured = true;
            self.secondary_press.cancel();
            if self.on_long_press.is_some() {
                self.long_press.arm((), ctx.input_time(), p.position);
            }
            ctx.capture_pointer();
            ctx.request_redraw();
            return EventResult::Handled;
        }
        EventResult::Ignored
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let interactive = self.on_press.is_some();
        let role = if interactive {
            Role::Button
        } else {
            Role::ListItem
        };
        ctx.push_container(
            role,
            |node| {
                node.set_label(self.title_text.as_str());
                if let Some(sub) = &self.sub_text {
                    node.set_description(sub.as_str());
                }
                if interactive {
                    node.add_action(Action::Click);
                }
                if let Some(on) = self.selected {
                    node.set_selected(on);
                }
            },
            |ctx| {
                if let Some(p) = &self.leading {
                    p.semantics_child(ctx);
                }
                if let Some(p) = &self.trailing {
                    p.semantics_child(ctx);
                }
            },
        );
    }

    frust::authoring::visit_children!(leading, trailing);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::{GlyphListView, glyph_list, glyph_list_item};
    use frust::SizedBox;
    use frust::authoring::text::TextContext;
    use peniko::{Brush, Color};
    use std::any::Any;

    /// One recorded fill; `radius` is `None` for a plain rect.
    #[derive(Clone, Debug, PartialEq)]
    struct Fill {
        origin: Point,
        size: Size,
        radius: Option<f64>,
        color: Color,
    }

    #[derive(Default)]
    struct Recorder {
        /// Every stroked line as `(p0, p1, color)`.
        strokes: Vec<(Point, Point, Color)>,
        /// Every rect and rounded-rect fill, in paint order.
        fills: Vec<Fill>,
        /// Every glyph run's brush, in paint order (the title's is first).
        inks: Vec<Brush>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, origin: Point, size: Size, color: Color) {
            self.fills.push(Fill {
                origin,
                size,
                radius: None,
                color,
            });
        }
        fn fill_rounded_rect(&mut self, origin: Point, size: Size, radius: f64, color: Color) {
            self.fills.push(Fill {
                origin,
                size,
                radius: Some(radius),
                color,
            });
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            self.inks.push(run.brush);
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.strokes.push((p0, p1, c));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
    }

    const WIDTH: f64 = 320.0;

    fn build<S: 'static>(view: &GlyphListRowView<S>) -> GlyphListRowWidget {
        let mut counter = 0u64;
        View::<S>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout(w: &mut GlyphListRowWidget, theme: Option<&frust::Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(
            &mut lctx,
            &BoxConstraints::new(Size::new(WIDTH, 0.0), Size::new(WIDTH, f64::INFINITY)),
        )
    }

    fn paint(w: &mut GlyphListRowWidget, size: Size, theme: Option<&frust::Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    /// `(min x, max x)` over the strokes painted in `color` above the hairline.
    fn stroke_span(rec: &Recorder, color: Color, below: f64) -> Option<(f64, f64)> {
        let xs: Vec<f64> = rec
            .strokes
            .iter()
            .filter(|(p0, _, c)| *c == color && p0.y < below)
            .flat_map(|(p0, p1, _)| [p0.x, p1.x])
            .collect();
        if xs.is_empty() {
            return None;
        }
        Some((
            xs.iter().copied().fold(f64::MAX, f64::min),
            xs.iter().copied().fold(f64::MIN, f64::max),
        ))
    }

    /// The unthemed accent and muted colours (the check's and chevron's).
    fn accent_and_muted() -> (Color, Color) {
        let (_, _, _, _, accent, _, muted) = resolve_colors(None);
        (accent, muted)
    }

    fn full_row() -> GlyphListRowView<()> {
        glyph_list_row("deploy")
            .sub("staged")
            .leading(SizedBox::<()>(Some(24.0), Some(24.0)))
            .meta("2m")
            .trailing(SizedBox::<()>(Some(40.0), Some(20.0)))
            .selected(true)
            .chevron(true)
    }

    #[test]
    fn slots_lay_out_in_order_at_the_list_row_height() {
        let mut w = build(&full_row());
        let size = layout(&mut w, None);
        assert_eq!(size.width, WIDTH);

        // The list's row height for the same text.
        let list: GlyphListView<()> = glyph_list(vec![
            glyph_list_item("$", "deploy").sub("staged").meta("2m"),
        ]);
        let mut counter = 0u64;
        let mut lw = View::<()>::build(&list, &mut BuildCtx::new(&mut counter));
        let mut tcx = TextContext::new();
        // One row, so the list's height is that row's height.
        let list_row_h = lw.layout(
            &mut LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
            &BoxConstraints::new(Size::new(WIDTH, 0.0), Size::new(WIDTH, f64::INFINITY)),
        );
        assert_eq!(size.height, list_row_h.height);

        // leading | title | meta | trailing | check | chevron.
        let leading = w.leading.as_ref().unwrap();
        let lo = leading.origin();
        assert_eq!(
            lo.x,
            ROW_PAD_X + (GLYPH_BOX - 24.0) / 2.0,
            "centred in the box"
        );
        assert_eq!(lo.y, (size.height - 24.0) / 2.0, "vertically centred");
        assert_eq!(w.text_x, ROW_PAD_X + GLYPH_BOX + GLYPH_GAP);
        assert!(lo.x + 24.0 <= w.text_x);

        assert!(w.text_x + w.title_size.width <= w.meta_x - CHEVRON_GAP + 1e-9);
        let trailing = w.trailing.as_ref().unwrap();
        let to = trailing.origin();
        assert!(w.meta_x + w.meta_size.width + CHEVRON_GAP <= to.x + 1e-9);
        assert_eq!(to.y, (size.height - 20.0) / 2.0);

        let rec = paint(&mut w, size, None);
        let (accent, muted) = accent_and_muted();
        let below = size.height - DIVIDER_WIDTH;
        let (check_min, check_max) = stroke_span(&rec, accent, below).expect("check painted");
        let (chevron_min, chevron_max) = stroke_span(&rec, muted, below).expect("chevron");
        assert!(
            to.x + 40.0 + CHEVRON_GAP <= check_min + 1e-9,
            "check after trailing"
        );
        assert!(check_max < chevron_min, "chevron after check");
        assert!(chevron_max <= size.width - ROW_PAD_X + 1e-9);
    }

    #[test]
    fn a_wider_leading_view_widens_the_box() {
        let view: GlyphListRowView<()> =
            glyph_list_row("deploy").leading(SizedBox::<()>(Some(60.0), Some(20.0)));
        let mut w = build(&view);
        layout(&mut w, None);
        assert_eq!(w.leading.as_ref().unwrap().origin().x, ROW_PAD_X);
        assert_eq!(w.text_x, ROW_PAD_X + 60.0 + GLYPH_GAP);
    }

    #[test]
    fn long_title_ellipsizes_without_overlapping_trailing() {
        let long = "a very long deployment title that cannot possibly fit ".repeat(8);
        let short: GlyphListRowView<()> = glyph_list_row("deploy");
        let mut ws = build(&short);
        layout(&mut ws, None);

        let view: GlyphListRowView<()> = glyph_list_row(long)
            .meta("2m")
            .trailing(SizedBox::<()>(Some(40.0), Some(20.0)))
            .chevron(true);
        let mut w = build(&view);
        let size = layout(&mut w, None);
        assert!(
            (w.title_size.height - ws.title_size.height).abs() < 1e-6,
            "one line, not wrapped"
        );
        assert!(w.title_size.width <= w.text_max + 1e-3);
        let right = w.text_x + w.title_size.width;
        assert!(right <= w.meta_x - CHEVRON_GAP + 1e-3, "stays left of meta");
        assert!(right < w.trailing.as_ref().unwrap().origin().x);
        assert_eq!(size.height, ws.size.height, "row height unchanged");
    }

    #[derive(Default)]
    struct Taps {
        row: u32,
        button: u32,
        long: u32,
        context: u32,
    }

    fn tap_view(_: &mut Taps) -> GlyphListRowView<Taps> {
        glyph_list_row("deploy")
            .trailing(frust::button("undo", |s: &mut Taps| s.button += 1))
            .on_press(|s: &mut Taps| s.row += 1)
    }

    fn ptr(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button: frust_core::PointerButton::Primary,
        })
    }

    #[test]
    fn on_press_fires_on_a_row_tap_and_not_on_a_trailing_button_tap() {
        let mut root: frust_core::RenderRoot<Taps, GlyphListRowView<Taps>> =
            frust_core::RenderRoot::new();
        let mut state = Taps::default();
        root.rebuild(&mut tap_view, &mut state);
        let mut tcx = TextContext::new();
        let size = root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);

        // The trailing button's bounds, from the inspector.
        let button = root
            .inspect()
            .into_iter()
            .find(|n| n.type_name.contains("Button"))
            .expect("the trailing button is in the tree")
            .bounds;
        let on_button = button.center();
        let on_title = Point::new(ROW_PAD_X + 4.0, size.height / 2.0);
        assert!(!button.contains(on_title));

        root.event(&mut state, &ptr(PointerPhase::Down, on_title));
        root.event(&mut state, &ptr(PointerPhase::Up, on_title));
        assert_eq!((state.row, state.button), (1, 0), "row tap fires on_press");

        root.event(&mut state, &ptr(PointerPhase::Down, on_button));
        root.event(&mut state, &ptr(PointerPhase::Up, on_button));
        assert_eq!(
            (state.row, state.button),
            (1, 1),
            "a trailing button tap goes to the button only"
        );
    }

    #[test]
    fn release_outside_and_cancel_do_not_fire() {
        let view = tap_view(&mut Taps::default());
        let mut w = build(&view);
        let size = layout(&mut w, None);
        let inside = Point::new(ROW_PAD_X + 4.0, size.height / 2.0);
        let outside = Point::new(ROW_PAD_X + 4.0, size.height + 40.0);
        let mut state = Taps::default();
        let mut dispatch = |w: &mut GlyphListRowWidget, e: &InputEvent| {
            let sa: &mut dyn Any = &mut state;
            let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(WIDTH, 400.0));
            w.event(&mut ctx, e)
        };
        dispatch(&mut w, &ptr(PointerPhase::Down, inside));
        assert!(w.pressed && w.captured);
        dispatch(&mut w, &ptr(PointerPhase::Move, outside));
        assert!(!w.pressed, "the wash leaves with the pointer");
        dispatch(&mut w, &ptr(PointerPhase::Up, outside));
        dispatch(&mut w, &ptr(PointerPhase::Down, inside));
        dispatch(&mut w, &ptr(PointerPhase::Cancel, inside));
        assert!(!w.pressed && !w.captured);
        dispatch(&mut w, &ptr(PointerPhase::Up, inside));
        assert_eq!(state.row, 0);
    }

    #[test]
    fn a_leading_press_released_over_the_trailing_slot_ends_at_the_leading_captor() {
        use crate::test_support::{ProbeHits, probe};
        let lead = Rc::new(ProbeHits::default());
        let trail = Rc::new(ProbeHits::default());
        let view: GlyphListRowView<Taps> = glyph_list_row("deploy")
            .leading(probe(24.0, 24.0, &lead))
            .trailing(probe(40.0, 20.0, &trail))
            .on_press(|s: &mut Taps| s.row += 1);
        let mut w = build(&view);
        layout(&mut w, None);
        let centre = |p: &ChildPod| {
            Point::new(
                p.origin().x + p.size().width / 2.0,
                p.origin().y + p.size().height / 2.0,
            )
        };
        let on_leading = centre(w.leading.as_ref().unwrap());
        let on_trailing = centre(w.trailing.as_ref().unwrap());
        let mut state = Taps::default();
        let mut dispatch = |w: &mut GlyphListRowWidget, e: &InputEvent| {
            let sa: &mut dyn Any = &mut state;
            let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(WIDTH, 400.0));
            w.event(&mut ctx, e)
        };

        dispatch(&mut w, &ptr(PointerPhase::Down, on_leading));
        assert_eq!(
            lead.downs.get(),
            1,
            "precondition: the leading slot captured"
        );
        dispatch(&mut w, &ptr(PointerPhase::Move, on_trailing));
        dispatch(&mut w, &ptr(PointerPhase::Up, on_trailing));
        assert_eq!(lead.taps.get(), 1, "the leading captor saw the Up");
        assert!(!w.leading.as_ref().unwrap().is_active());
        assert_eq!(
            (trail.downs.get(), trail.taps.get()),
            (0, 0),
            "the trailing slot saw none of it"
        );
        assert!(!w.captured);
        assert_eq!(state.row, 0, "the row's own press never fired");
    }

    #[test]
    fn a_row_without_on_press_ignores_presses() {
        let view: GlyphListRowView<()> = glyph_list_row("deploy");
        let mut w = build(&view);
        let size = layout(&mut w, None);
        let mut state = ();
        let sa: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(sa, Point::ZERO, size);
        let r = w.event(
            &mut ctx,
            &ptr(PointerPhase::Down, Point::new(20.0, size.height / 2.0)),
        );
        assert_eq!(r, EventResult::Ignored);
        assert!(!w.captured);
    }

    #[test]
    fn a_non_baseline_theme_changes_the_mark_colour() {
        let sentinel = Color::from_rgb8(0x12, 0x34, 0x56);
        let mut theme = crate::baseline();
        theme.light.primary = sentinel;
        theme.dark.primary = sentinel;
        let mut w = build(&full_row());
        let size = layout(&mut w, Some(&theme));
        let rec = paint(&mut w, size, Some(&theme));
        let below = size.height - DIVIDER_WIDTH;
        assert!(stroke_span(&rec, sentinel, below).is_some());
        let (baseline_accent, _) = accent_and_muted();
        assert!(stroke_span(&rec, baseline_accent, below).is_none());
    }

    #[test]
    fn only_a_selected_row_paints_the_check_and_both_reserve_it() {
        let (accent, _) = accent_and_muted();
        let mut on = build(&glyph_list_row::<()>("deploy").selected(true));
        let mut off = build(&glyph_list_row::<()>("deploy").selected(false));
        let mut plain = build(&glyph_list_row::<()>("deploy"));
        let size = layout(&mut on, None);
        layout(&mut off, None);
        layout(&mut plain, None);
        assert_eq!(on.text_max, off.text_max);
        assert!(plain.text_max > on.text_max);
        let below = size.height - DIVIDER_WIDTH;
        assert!(stroke_span(&paint(&mut on, size, None), accent, below).is_some());
        assert!(stroke_span(&paint(&mut off, size, None), accent, below).is_none());
    }

    #[test]
    fn the_hairline_is_drawn_inside_the_bottom_edge_unless_turned_off() {
        let (_, _, divider, _, _, _, _) = resolve_colors(None);
        let mut with = build(&glyph_list_row::<()>("deploy"));
        let size = layout(&mut with, None);
        let rec = paint(&mut with, size, None);
        let line = rec
            .strokes
            .iter()
            .find(|(_, _, c)| *c == divider)
            .expect("hairline painted by default");
        assert!(line.0.y < size.height && line.0.y > size.height - DIVIDER_WIDTH - 1e-9);

        let mut without = build(&glyph_list_row::<()>("deploy").divider(false));
        layout(&mut without, None);
        let rec = paint(&mut without, size, None);
        assert!(rec.strokes.iter().all(|(_, _, c)| *c != divider));
    }

    #[test]
    fn rebuild_with_a_changed_slot_view_updates_the_child() {
        let a: GlyphListRowView<()> =
            glyph_list_row("deploy").trailing(SizedBox::<()>(Some(20.0), Some(20.0)));
        let b: GlyphListRowView<()> =
            glyph_list_row("deploy").trailing(SizedBox::<()>(Some(40.0), Some(20.0)));
        let mut w = build(&a);
        layout(&mut w, None);
        assert_eq!(w.trailing.as_ref().unwrap().size().width, 20.0);

        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&b, &a, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(flags.contains(ChangeFlags::LAYOUT));
        layout(&mut w, None);
        assert_eq!(w.trailing.as_ref().unwrap().size().width, 40.0);

        // Removing the slot tears the pod down; adding one back builds it.
        let none: GlyphListRowView<()> = glyph_list_row("deploy");
        View::<()>::rebuild(&none, &b, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(w.trailing.is_none());
        View::<()>::rebuild(&a, &none, &mut w, &mut BuildCtx::new(&mut counter));
        layout(&mut w, None);
        assert_eq!(w.trailing.as_ref().unwrap().size().width, 20.0);
    }

    #[test]
    fn semantics_is_one_row_node_with_selected_state_and_slot_children() {
        fn logic(s: &mut Taps) -> GlyphListRowView<Taps> {
            tap_view(s).sub("staged").selected(true)
        }
        let mut root: frust_core::RenderRoot<Taps, GlyphListRowView<Taps>> =
            frust_core::RenderRoot::new();
        let mut state = Taps::default();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, row) = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("deploy"))
            .expect("the row contributes a node labelled by its title");
        assert_eq!(row.role(), Role::Button);
        assert_eq!(row.description(), Some("staged"));
        assert_eq!(row.is_selected(), Some(true));
        assert!(
            !row.children().is_empty(),
            "the trailing button keeps its own node"
        );
    }

    // ---- Long-press and secondary tap ----------------------------------

    fn ft_ms(ms: f64) -> frust::FrameTime {
        frust::FrameTime::from_nanos((ms * 1_000_000.0) as u64)
    }

    /// A row logging every handler.
    fn menu_row(_: &mut Taps) -> GlyphListRowView<Taps> {
        glyph_list_row("deploy")
            .on_press(|s: &mut Taps| s.row += 1)
            .on_long_press(|s: &mut Taps| s.long += 1)
            .on_secondary_tap(|s: &mut Taps, _| s.context += 1)
    }

    fn send(w: &mut GlyphListRowWidget, state: &mut Taps, e: &InputEvent) -> EventResult {
        let sa: &mut dyn Any = state;
        let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(WIDTH, 400.0));
        w.event(&mut ctx, e)
    }

    /// One frame: paint at `ms` on both clocks, then the `Housekeeping` pass;
    /// returns whether paint asked for another frame.
    fn tick(w: &mut GlyphListRowWidget, state: &mut Taps, ms: f64) -> bool {
        let mut rec = Recorder::default();
        let mut ctx = PaintCtx::for_test(Point::ZERO, w.size, ft_ms(ms));
        w.paint(&mut ctx, &mut rec);
        let again = ctx.needs_frame();
        send(w, state, &InputEvent::Housekeeping);
        again
    }

    fn button(phase: PointerPhase, p: Point, button: frust_core::PointerButton) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button,
        })
    }

    /// A built, laid-out [`menu_row`] and a point on its title.
    fn menu_widget() -> (GlyphListRowWidget, Point) {
        let mut w = build(&menu_row(&mut Taps::default()));
        let size = layout(&mut w, None);
        (w, Point::new(ROW_PAD_X + 4.0, size.height / 2.0))
    }

    /// A built root over [`menu_row`] and a point on its title.
    fn menu_root() -> (
        frust_core::RenderRoot<Taps, GlyphListRowView<Taps>>,
        Taps,
        Point,
    ) {
        let mut root: frust_core::RenderRoot<Taps, GlyphListRowView<Taps>> =
            frust_core::RenderRoot::new();
        let mut state = Taps::default();
        root.rebuild(&mut menu_row, &mut state);
        let mut tcx = TextContext::new();
        let size = root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);
        (root, state, Point::new(ROW_PAD_X + 4.0, size.height / 2.0))
    }

    #[test]
    fn a_chorded_secondary_click_cancels_a_held_primary_press() {
        use frust_core::PointerButton::{Primary, Secondary};
        let (mut root, mut state, p) = menu_root();
        for (phase, b) in [
            (PointerPhase::Down, Primary),
            (PointerPhase::Down, Secondary),
            (PointerPhase::Up, Secondary),
            (PointerPhase::Up, Primary),
        ] {
            root.event(&mut state, &button(phase, p, b));
            root.event(&mut state, &InputEvent::Housekeeping);
        }
        assert_eq!(
            (state.row, state.context, state.long),
            (0, 0, 0),
            "neither the primary press nor the secondary tap fires"
        );
        // The row is usable afterwards.
        root.event(&mut state, &button(PointerPhase::Down, p, Primary));
        root.event(&mut state, &button(PointerPhase::Up, p, Primary));
        assert_eq!(state.row, 1);
    }

    #[test]
    fn a_secondary_up_after_a_later_primary_down_fires_no_secondary_tap() {
        use frust_core::PointerButton::{Primary, Secondary};
        let (mut root, mut state, p) = menu_root();
        root.event(&mut state, &button(PointerPhase::Down, p, Secondary));
        root.event(&mut state, &button(PointerPhase::Down, p, Primary));
        root.event(&mut state, &button(PointerPhase::Up, p, Secondary));
        assert_eq!(state.context, 0, "the secondary press was outdated");
        root.event(&mut state, &button(PointerPhase::Up, p, Primary));
        assert_eq!(state.context, 0);
    }

    #[test]
    fn a_held_row_fires_on_long_press_once_and_its_release_no_on_press() {
        let mut root: frust_core::RenderRoot<Taps, GlyphListRowView<Taps>> =
            frust_core::RenderRoot::new();
        let mut state = Taps::default();
        root.rebuild(&mut menu_row, &mut state);
        let mut tcx = TextContext::new();
        let size = root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);
        root.paint(&mut frust_core::DiscardScene, frust::FrameTime::ZERO);
        let p = Point::new(ROW_PAD_X + 4.0, size.height / 2.0);

        root.event(&mut state, &ptr(PointerPhase::Down, p));
        for ms in [100.0, 499.0] {
            let outcome = root.paint(&mut frust_core::DiscardScene, ft_ms(ms));
            assert!(outcome.needs_frame, "a timed press keeps frames coming");
            root.event(&mut state, &InputEvent::Housekeeping);
            assert_eq!(state.long, 0, "not yet at {ms} ms");
        }
        root.paint(&mut frust_core::DiscardScene, ft_ms(500.0));
        assert_eq!(state.long, 0, "paint only queues it");
        root.event(&mut state, &InputEvent::Housekeeping);
        assert_eq!(state.long, 1);
        root.paint(&mut frust_core::DiscardScene, ft_ms(700.0));
        root.event(&mut state, &InputEvent::Housekeeping);
        root.event(&mut state, &ptr(PointerPhase::Up, p));
        root.event(&mut state, &InputEvent::Housekeeping);
        assert_eq!((state.long, state.row, state.context), (1, 0, 0), "once");
    }

    #[test]
    fn a_release_before_the_threshold_presses_and_fires_no_long_press() {
        let (mut w, p) = menu_widget();
        let mut state = Taps::default();
        send(&mut w, &mut state, &ptr(PointerPhase::Down, p));
        tick(&mut w, &mut state, 499.0);
        send(&mut w, &mut state, &ptr(PointerPhase::Up, p));
        assert!(!tick(&mut w, &mut state, 1000.0), "a released row rests");
        assert_eq!((state.row, state.long), (1, 0));
    }

    #[test]
    fn moving_past_the_slop_or_leaving_the_row_cancels_the_long_press() {
        let (mut w, p) = menu_widget();
        let mut state = Taps::default();
        let far = p + Vec2::new(frust::input::TOUCH_SLOP + 2.0, 0.0);
        send(&mut w, &mut state, &ptr(PointerPhase::Down, p));
        send(&mut w, &mut state, &ptr(PointerPhase::Move, far));
        assert!(!tick(&mut w, &mut state, 800.0), "the timer stopped");
        send(&mut w, &mut state, &ptr(PointerPhase::Up, far));
        assert_eq!((state.row, state.long), (1, 0), "still a press inside");

        let outside = Point::new(p.x, w.size.height + 40.0);
        send(&mut w, &mut state, &ptr(PointerPhase::Down, p));
        send(&mut w, &mut state, &ptr(PointerPhase::Move, outside));
        send(&mut w, &mut state, &ptr(PointerPhase::Move, p));
        assert!(
            !tick(&mut w, &mut state, 1600.0),
            "coming back does not re-arm"
        );
        send(&mut w, &mut state, &ptr(PointerPhase::Up, p));
        assert_eq!((state.row, state.long), (2, 0));
    }

    #[test]
    fn a_fired_long_press_keeps_the_capture_and_a_cancel_drops_a_queued_one() {
        let (mut w, p) = menu_widget();
        let mut state = Taps::default();
        send(&mut w, &mut state, &ptr(PointerPhase::Down, p));
        tick(&mut w, &mut state, 500.0);
        assert_eq!(state.long, 1);
        assert!(w.captured, "the capture holds until the Up");
        send(&mut w, &mut state, &ptr(PointerPhase::Up, p));
        assert_eq!(state.row, 0);

        send(&mut w, &mut state, &ptr(PointerPhase::Down, p));
        let mut rec = Recorder::default();
        let mut ctx = PaintCtx::for_test(Point::ZERO, w.size, ft_ms(500.0));
        w.paint(&mut ctx, &mut rec);
        send(&mut w, &mut state, &ptr(PointerPhase::Cancel, p));
        send(&mut w, &mut state, &InputEvent::Housekeeping);
        assert_eq!((state.long, state.row), (1, 0), "cancelled before delivery");
    }

    #[test]
    fn a_row_with_only_on_long_press_takes_the_press() {
        let view: GlyphListRowView<Taps> =
            glyph_list_row("deploy").on_long_press(|s: &mut Taps| s.long += 1);
        let mut w = build(&view);
        let size = layout(&mut w, None);
        let p = Point::new(20.0, size.height / 2.0);
        let mut state = Taps::default();
        let r = send(&mut w, &mut state, &ptr(PointerPhase::Down, p));
        assert_eq!(r, EventResult::Handled);
        assert!(w.captured);
        tick(&mut w, &mut state, 500.0);
        send(&mut w, &mut state, &ptr(PointerPhase::Up, p));
        assert_eq!(state.long, 1);
        // A quick tap on it fires nothing at all.
        send(&mut w, &mut state, &ptr(PointerPhase::Down, p));
        send(&mut w, &mut state, &ptr(PointerPhase::Up, p));
        assert_eq!((state.long, state.row), (1, 0));
    }

    #[test]
    fn a_secondary_click_fires_on_secondary_tap_without_a_press() {
        use frust_core::PointerButton::Secondary;
        let (mut w, p) = menu_widget();
        let mut state = Taps::default();
        let r = send(
            &mut w,
            &mut state,
            &button(PointerPhase::Down, p, Secondary),
        );
        assert_eq!(r, EventResult::Handled);
        assert!(!w.captured && !w.pressed, "no press and no capture");
        send(&mut w, &mut state, &button(PointerPhase::Up, p, Secondary));
        assert_eq!((state.context, state.row, state.long), (1, 0, 0));

        // An Up outside the row fires nothing.
        let outside = Point::new(p.x, w.size.height + 40.0);
        send(
            &mut w,
            &mut state,
            &button(PointerPhase::Down, p, Secondary),
        );
        send(
            &mut w,
            &mut state,
            &button(PointerPhase::Up, outside, Secondary),
        );
        assert_eq!(state.context, 1);
    }

    /// Secondary taps on each of two stacked rows.
    #[derive(Default)]
    struct Pair {
        a: u32,
        b: u32,
    }

    /// Row `a` over row `b` in a `Column`, each counting its secondary taps.
    fn row_pair(_: &mut Pair) -> frust::FlexView<Pair> {
        frust::Column((
            glyph_list_row("a").on_secondary_tap(|s: &mut Pair, _| s.a += 1),
            glyph_list_row("b").on_secondary_tap(|s: &mut Pair, _| s.b += 1),
        ))
    }

    #[derive(Default)]
    struct Details {
        taps: Vec<SecondaryTapDetails>,
    }

    fn detail_rows(_: &mut Details) -> frust::FlexView<Details> {
        frust::Column((
            glyph_list_row("a").on_secondary_tap(|s: &mut Details, d| s.taps.push(d)),
            glyph_list_row("b").on_secondary_tap(|s: &mut Details, d| s.taps.push(d)),
        ))
    }

    #[test]
    fn a_secondary_tap_reports_the_row_local_up_position_and_modifiers() {
        use frust_core::PointerButton::Secondary;
        let (probe, _) = menu_widget();
        let h = probe.size.height;
        let mut root: frust_core::RenderRoot<Details, frust::FlexView<Details>> =
            frust_core::RenderRoot::new();
        let mut state = Details::default();
        root.rebuild(&mut detail_rows, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);
        let local = Point::new(ROW_PAD_X + 4.0, h / 2.0);
        let at = Point::new(local.x, h + local.y);
        root.event(&mut state, &button(PointerPhase::Down, at, Secondary));
        root.set_modifiers(frust::Modifiers::SHIFT);
        root.event(&mut state, &button(PointerPhase::Up, at, Secondary));
        assert_eq!(state.taps.len(), 1);
        assert_eq!(state.taps[0].local_position, local, "relative to row b");
        assert_eq!(state.taps[0].modifiers, frust::Modifiers::SHIFT);
    }

    #[test]
    fn a_secondary_press_released_on_the_other_row_fires_neither() {
        use frust_core::PointerButton::Secondary;
        let (probe, _) = menu_widget();
        let h = probe.size.height;
        let mut root: frust_core::RenderRoot<Pair, frust::FlexView<Pair>> =
            frust_core::RenderRoot::new();
        let mut state = Pair::default();
        root.rebuild(&mut row_pair, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);
        let (a, b) = (
            Point::new(ROW_PAD_X + 4.0, h / 2.0),
            Point::new(ROW_PAD_X + 4.0, h * 1.5),
        );
        // Routed: the uncaptured `Up` reaches only the row under it, so the
        // first press leaves row a's record behind.
        for (phase, at) in [
            (PointerPhase::Down, a),
            (PointerPhase::Up, b),
            (PointerPhase::Down, b),
            (PointerPhase::Up, a),
        ] {
            root.event(&mut state, &button(phase, at, Secondary));
        }
        assert_eq!(
            (state.a, state.b),
            (0, 0),
            "each press ended on the other row"
        );
        // A plain right-click on either row still fires that row, once.
        root.event(&mut state, &button(PointerPhase::Down, a, Secondary));
        root.event(&mut state, &button(PointerPhase::Up, a, Secondary));
        assert_eq!((state.a, state.b), (1, 0));
        root.event(&mut state, &button(PointerPhase::Down, b, Secondary));
        root.event(&mut state, &button(PointerPhase::Up, b, Secondary));
        assert_eq!((state.a, state.b), (1, 1));
    }

    #[test]
    fn without_the_handlers_a_secondary_press_is_ignored() {
        use frust_core::PointerButton::Secondary;
        let view = tap_view(&mut Taps::default());
        let mut w = build(&view);
        let size = layout(&mut w, None);
        let p = Point::new(ROW_PAD_X + 4.0, size.height / 2.0);
        let mut state = Taps::default();
        let r = send(
            &mut w,
            &mut state,
            &button(PointerPhase::Down, p, Secondary),
        );
        assert_eq!(r, EventResult::Ignored);
        send(&mut w, &mut state, &ptr(PointerPhase::Down, p));
        assert!(!tick(&mut w, &mut state, 1000.0), "no timer, no frames");
        send(&mut w, &mut state, &ptr(PointerPhase::Up, p));
        assert_eq!((state.row, state.long, state.context), (1, 0, 0));
    }

    // ---- Fill, corner radius and selected style ------------------------

    const STYLES: [GlyphRowSelected; 3] = [
        GlyphRowSelected::Check,
        GlyphRowSelected::Filled,
        GlyphRowSelected::Tinted,
    ];

    /// A theme whose every colour the row fills with is its own sentinel.
    fn sentinel_theme() -> frust::Theme {
        let mut theme = crate::baseline();
        for scheme in [&mut theme.light, &mut theme.dark] {
            scheme.surface_container = Color::from_rgb8(1, 0, 0);
            scheme.surface_container_high = Color::from_rgb8(2, 0, 0);
            scheme.primary = Color::from_rgb8(3, 0, 0);
            scheme.on_surface = Color::from_rgb8(4, 0, 0);
        }
        theme
    }

    /// Lay out and paint `view`, pressed or not.
    fn painted(
        view: &GlyphListRowView<()>,
        pressed: bool,
        theme: Option<&frust::Theme>,
    ) -> (Recorder, Size) {
        let mut w = build(view);
        let size = layout(&mut w, theme);
        w.pressed = pressed;
        (paint(&mut w, size, theme), size)
    }

    /// A fill covering the whole row.
    fn whole(size: Size, radius: Option<f64>, color: Color) -> Fill {
        Fill {
            origin: Point::ORIGIN,
            size,
            radius,
            color,
        }
    }

    /// `(background, raised, accent, title ink, press wash)` for `theme`.
    fn surface_colors(theme: Option<&frust::Theme>) -> (Color, Color, Color, Color, Color) {
        let (bg, _, _, raised, accent, title, _) = resolve_colors(theme);
        let wash = with_alpha(resolve_press_base(theme), PRESS_WASH_ALPHA);
        (bg, raised, accent, title, wash)
    }

    #[test]
    fn a_default_row_paints_a_square_surface_and_wash_only() {
        let theme = sentinel_theme();
        for theme in [None, Some(&theme)] {
            let (bg, _, accent, title, wash) = surface_colors(theme);
            let plain = glyph_list_row::<()>("deploy");

            let (rec, size) = painted(&plain, false, theme);
            assert_eq!(rec.fills, vec![whole(size, None, bg)]);
            assert_eq!(rec.strokes.len(), 1, "the hairline alone");
            assert_eq!(rec.inks.first(), Some(&Brush::Solid(title)));

            let (rec, size) = painted(&plain, true, theme);
            assert_eq!(
                rec.fills,
                vec![whole(size, None, bg), whole(size, None, wash)]
            );

            let selected = glyph_list_row::<()>("deploy").selected(true);
            let (rec, size) = painted(&selected, false, theme);
            assert_eq!(rec.fills, vec![whole(size, None, bg)], "no selected fill");
            assert_eq!(rec.inks.first(), Some(&Brush::Solid(title)));
            let below = size.height - DIVIDER_WIDTH;
            assert!(stroke_span(&rec, accent, below).is_some(), "the check");
        }
    }

    #[test]
    fn fill_none_paints_no_background() {
        let view = glyph_list_row::<()>("deploy").fill(GlyphRowFill::None);
        let (rec, _) = painted(&view, false, None);
        assert!(rec.fills.is_empty());

        let (_, _, _, _, wash) = surface_colors(None);
        let (rec, size) = painted(&view, true, None);
        assert_eq!(rec.fills, vec![whole(size, None, wash)]);
    }

    #[test]
    fn filled_and_tinted_paint_their_fill_and_no_check() {
        let theme = sentinel_theme();
        for theme in [None, Some(&theme)] {
            let (bg, raised, accent, title, wash) = surface_colors(theme);
            let tint = with_alpha(accent, 0.12);
            for (style, fill, ink) in [
                (GlyphRowSelected::Filled, raised, title),
                (GlyphRowSelected::Tinted, tint, accent),
            ] {
                let row = || {
                    glyph_list_row::<()>("deploy")
                        .selected(true)
                        .selected_style(style)
                };
                let (rec, size) = painted(&row(), true, theme);
                assert_eq!(
                    rec.fills,
                    vec![
                        whole(size, None, bg),
                        whole(size, None, fill),
                        whole(size, None, wash),
                    ],
                    "{style:?}"
                );
                assert_eq!(rec.inks.first(), Some(&Brush::Solid(ink)), "{style:?}");
                assert_eq!(rec.strokes.len(), 1, "{style:?}: the hairline alone");

                let (rec, size) = painted(&row().fill(GlyphRowFill::None), false, theme);
                assert_eq!(rec.fills, vec![whole(size, None, fill)], "{style:?}");
            }
        }
    }

    #[test]
    fn a_radius_reaches_every_surface_fill_and_is_clamped() {
        let row = |radius| {
            glyph_list_row::<()>("deploy")
                .selected(true)
                .selected_style(GlyphRowSelected::Filled)
                .corner_radius(radius)
        };
        let (rec, size) = painted(&row(6.0), true, None);
        assert_eq!(rec.fills.len(), 3);
        assert!(rec.fills.iter().all(|f| f.radius == Some(6.0)));

        let (rec, _) = painted(&row(1_000.0), true, None);
        let half = Some(size.height / 2.0);
        assert!(rec.fills.iter().all(|f| f.radius == half));

        for bad in [0.0, -4.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let (rec, _) = painted(&row(bad), true, None);
            assert!(rec.fills.iter().all(|f| f.radius.is_none()), "{bad}");
        }
    }

    #[test]
    fn only_the_check_style_reserves_the_mark_width() {
        let text_max = |view: GlyphListRowView<()>| {
            let mut w = build(&view);
            layout(&mut w, None);
            w.text_max
        };
        let row = || glyph_list_row::<()>("deploy").chevron(true);
        let plain = text_max(row());
        for on in [false, true] {
            assert!(text_max(row().selected(on)) < plain);
            for style in [GlyphRowSelected::Filled, GlyphRowSelected::Tinted] {
                assert_eq!(text_max(row().selected(on).selected_style(style)), plain);
            }
        }
    }

    #[test]
    fn selected_style_leaves_an_unselected_row_unpainted() {
        let (bg, _, _, title, _) = surface_colors(None);
        for style in STYLES {
            for view in [
                glyph_list_row::<()>("deploy").selected_style(style),
                glyph_list_row::<()>("deploy")
                    .selected(false)
                    .selected_style(style),
            ] {
                let (rec, size) = painted(&view, false, None);
                assert_eq!(rec.fills, vec![whole(size, None, bg)], "{style:?}");
                assert_eq!(rec.inks.first(), Some(&Brush::Solid(title)), "{style:?}");
                assert_eq!(rec.strokes.len(), 1, "{style:?}: no check");
            }
        }
    }

    #[test]
    fn semantics_reports_selected_under_every_style() {
        for style in STYLES {
            for on in [false, true] {
                let mut logic =
                    |_: &mut ()| glyph_list_row("deploy").selected(on).selected_style(style);
                let mut root: frust_core::RenderRoot<(), GlyphListRowView<()>> =
                    frust_core::RenderRoot::new();
                root.rebuild(&mut logic, &mut ());
                let mut tcx = TextContext::new();
                root.layout_with_text(Size::new(WIDTH, 400.0), &mut tcx as &mut dyn Any);
                let update = root.semantics();
                let (_, row) = update
                    .nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some("deploy"))
                    .expect("the row's node");
                assert_eq!(row.is_selected(), Some(on), "{style:?}");
            }
        }
    }

    #[test]
    fn rebuild_reacts_to_fill_radius_and_selected_style() {
        let base = || glyph_list_row::<()>("deploy").selected(true);
        let bare = || base().fill(GlyphRowFill::None);
        let round = || base().corner_radius(5.0);
        let tinted = || round().selected_style(GlyphRowSelected::Tinted);
        let rebuild =
            |w: &mut GlyphListRowWidget, prev: GlyphListRowView<()>, next: GlyphListRowView<()>| {
                let mut counter = 0u64;
                View::<()>::rebuild(&next, &prev, w, &mut BuildCtx::new(&mut counter))
            };
        let mut w = build(&base());
        let size = layout(&mut w, None);
        let (bg, _, accent, title, _) = surface_colors(None);

        assert_eq!(rebuild(&mut w, base(), base()), ChangeFlags::NONE);

        assert_eq!(rebuild(&mut w, base(), bare()), ChangeFlags::PAINT);
        assert!(paint(&mut w, size, None).fills.is_empty());

        assert_eq!(rebuild(&mut w, bare(), round()), ChangeFlags::PAINT);
        let rec = paint(&mut w, size, None);
        assert_eq!(rec.fills, vec![whole(size, Some(5.0), bg)]);

        let flags = rebuild(&mut w, round(), tinted());
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert!(flags.contains(ChangeFlags::PAINT));
        layout(&mut w, None);
        let rec = paint(&mut w, size, None);
        assert_eq!(rec.fills.len(), 2);
        assert_eq!(rec.inks.first(), Some(&Brush::Solid(accent)));

        // Back to the check: the title ink is reshaped too.
        rebuild(&mut w, tinted(), base());
        layout(&mut w, None);
        let rec = paint(&mut w, size, None);
        assert_eq!(rec.fills, vec![whole(size, None, bg)]);
        assert_eq!(rec.inks.first(), Some(&Brush::Solid(title)));
    }

    /// Every glyph painted in the title's row, as `(count, ink)` per run.
    #[derive(Default)]
    struct Runs(Vec<(usize, Brush)>);

    impl PaintScene for Runs {
        fn fill_rect(&mut self, _o: Point, _s: Size, _c: Color) {}
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            self.0.push((run.glyphs.len(), run.brush));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
    }

    fn title_runs(view: GlyphListRowView<()>, theme: Option<&frust::Theme>) -> Vec<(usize, Brush)> {
        let mut w = build(&view);
        let size = layout(&mut w, theme);
        let mut runs = Runs::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut ctx, &mut runs);
        runs.0
    }

    fn inked(runs: &[(usize, Brush)], ink: Color) -> usize {
        runs.iter()
            .filter(|(_, b)| *b == Brush::Solid(ink))
            .map(|(n, _)| n)
            .sum()
    }

    fn row(title: &str) -> GlyphListRowView<()> {
        glyph_list_row(title)
    }

    #[test]
    fn no_ranges_keep_the_plain_title_path() {
        let plain = title_runs(row("deploy"), None);
        assert_eq!(title_runs(row("deploy").matches(Vec::new()), None), plain);
        #[allow(clippy::reversed_empty_ranges)]
        let bad = vec![50..60, 3..2, 4..4];
        let w = build(&row("deploy").matches(bad.clone()));
        assert!(matches!(w.title, Title::Plain(_)));
        assert_eq!(title_runs(row("deploy").matches(bad), None), plain);
    }

    #[test]
    fn one_range_colours_exactly_those_characters() {
        let theme = crate::baseline();
        for theme in [None, Some(&theme)] {
            let (_, _, _, _, accent, ink, _) = resolve_colors(theme);
            let matches = std::iter::once(1..4).collect::<Vec<_>>();
            let runs = title_runs(row("deploy").matches(matches), theme);
            assert_eq!(
                (inked(&runs, accent), inked(&runs, ink)),
                (3, 3),
                "{runs:?}"
            );
        }
    }

    #[test]
    fn awkward_ranges_are_clamped_or_merged() {
        let (_, _, _, _, accent, ink, _) = resolve_colors(None);
        // Byte 2 is inside the two-byte `é`: widened to the whole character.
        let mid = std::iter::once(0..2).collect::<Vec<_>>();
        let runs = title_runs(row("héllo").matches(mid), None);
        assert_eq!((inked(&runs, accent), inked(&runs, ink)), (2, 3));
        let past = std::iter::once(3..99).collect::<Vec<_>>();
        let runs = title_runs(row("deploy").matches(past), None);
        assert_eq!((inked(&runs, accent), inked(&runs, ink)), (3, 3));
        let overlapping = vec![2..5, 0..3];
        let runs = title_runs(row("deploy").matches(overlapping), None);
        assert_eq!((inked(&runs, accent), inked(&runs, ink)), (5, 1));
        assert_eq!(sanitize_ranges("héllo", &[2..3, 0..1, 9..20]), vec![0..3]);
    }

    #[test]
    fn a_long_matched_title_still_truncates_within_the_row() {
        let long = "a very long row title that cannot fit ".repeat(4);
        let len = long.len();
        let mut plain = build(&row(&long));
        layout(&mut plain, None);
        // A match at the start and one that the cut removes.
        let mut w = build(&row(&long).matches(vec![0..6, len - 6..len]));
        layout(&mut w, None);
        assert!(w.title_size.width <= w.text_max + 1e-3);
        assert!((w.title_size.height - plain.title_size.height).abs() < 1e-6);
        let Title::Matched(MatchedTitle {
            layout: Some(laid), ..
        }) = &w.title
        else {
            panic!("a matched title was laid out");
        };
        assert_eq!(laid.line_count(), 1);
    }

    #[test]
    fn rebuild_with_changed_matches_reshapes_the_title() {
        let base = || row("deploy");
        let matched = || row("deploy").matches(std::iter::once(0..2).collect::<Vec<_>>());
        let (_, _, _, _, accent, ..) = resolve_colors(None);
        let rebuild =
            |w: &mut GlyphListRowWidget, prev: GlyphListRowView<()>, next: GlyphListRowView<()>| {
                let mut counter = 0u64;
                View::<()>::rebuild(&next, &prev, w, &mut BuildCtx::new(&mut counter))
            };
        let mut w = build(&base());
        let size = layout(&mut w, None);

        let flags = rebuild(&mut w, base(), matched());
        assert_eq!(flags, ChangeFlags::LAYOUT | ChangeFlags::PAINT);
        layout(&mut w, None);
        assert!(
            paint(&mut w, size, None)
                .inks
                .contains(&Brush::Solid(accent))
        );
        assert_eq!(rebuild(&mut w, matched(), matched()), ChangeFlags::NONE);

        rebuild(&mut w, matched(), base());
        layout(&mut w, None);
        assert!(
            !paint(&mut w, size, None)
                .inks
                .contains(&Brush::Solid(accent))
        );
    }
}
