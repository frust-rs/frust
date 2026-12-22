//! [`glyph_two_pane`]/[`GlyphTwoPaneView`]: a two-pane layout for settings-style
//! screens: a scrolling list of sections on the leading side, the selected
//! section's detail on the other. [`pane_section`] describes one list entry.
//!
//! One custom widget owns both panes and reads its incoming width in layout
//! (`bc.max().width`) to pick the mode:
//!
//! - at or above [`GlyphTwoPaneView::breakpoint`] (default 640): the list
//!   ([`GlyphTwoPaneView::list_width`], default 240) and the detail show side by
//!   side with a hairline between; with nothing selected the detail side shows
//!   [`GlyphTwoPaneView::empty_detail`] when one is set;
//! - below it: ONE pane, the list while nothing is selected and the detail once
//!   a section is. In that detail mode a back row tops the pane and calls
//!   [`GlyphTwoPaneView::on_back`] (the app clears its selection); without an
//!   `on_back` no back row is drawn, so the app must give single-pane screens
//!   one (or its platform back).
//!
//! The detail's [`ChildPod`] stays mounted whichever pane shows, so its state
//! survives the width crossing the breakpoint while a section is selected. The
//! pane that is not showing is never laid out, painted, hit-tested, offered
//! focus-routed input or published to semantics: input follows what is
//! reachable.
//!
//! Selection is controlled ([`GlyphTwoPaneView::selected`]); the widget only
//! reports through [`GlyphTwoPaneView::on_select`]. Rows are this crate's
//! [`glyph_list_row`] (leading glyph or icon, `detail` as meta, `badge` as a
//! trailing [`badge`](crate::badge)), the selected one carrying the list's
//! selected mark; group captions are [`section_header`]s. Padding is 16 x 10
//! around the list and the row gap 2. The rows' fill, corner radius and selected
//! style are the list row's, set with `row_fill` / `row_corner_radius` /
//! `row_selected_style`. The list scrolls on its own; the detail gets the pane's
//! bounds and is not wrapped in a scroll view. The optional `list_header` /
//! `detail_header` are fixed rows above each pane (the detail header shows with
//! a selected section only). The optional `list_footer` is pinned at the bottom
//! of the list pane at its natural height; the list scrolls in what is left
//! between header and footer, so no row ends up covered.
//!
//! Input: the widget is one Tab stop; with focus, Up/Down move the selection
//! through the sections in listed order (groups gathered under their caption),
//! Home/End jump, each firing `on_select`. In single-pane list mode that opens
//! the detail, the one way the keyboard reaches it, and Escape in detail mode
//! with an `on_back` goes back. A focused control inside a visible pane gets the
//! key first. A primary mouse press in the list takes focus.
//!
//! Semantics: a `List` holding the rows (each a button node with its selected
//! state) and captions as headings, followed by the footer (outside the `List`,
//! and after the list in focus order); the detail is a `Region` labelled by the
//! selected section's title; the back row is a `Button` advertising
//! `Action::Click` with bounds equal to its hit rect (slot 0 of this widget's
//! own nodes).
//!
//! Tokens: hairline `outline_variant`, back label `primary` in the list's title
//! style, pressed wash `on_surface`; each falls back to the list's unthemed
//! constant.

use std::rc::Rc;

use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedArgCallback,
    ErasedCallback, EventCtx, EventResult, InputEvent, Key, KeyEvent, LayoutCtx, Modifiers,
    NamedKey, PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase, PointerSource, Role,
    SemanticsCtx, View, Widget,
};
use frust::{EdgeInsets, IconData, Padding, Theme, column, icon, scroll_view, text};
use kurbo::{Point, Rect, Size, Vec2};

use crate::badge::{BadgeVariant, badge};
use crate::list::{
    DIVIDER_WIDTH, GlyphLabel, PRESS_WASH_ALPHA, resolve_colors, resolve_press_base, title_style,
    with_alpha,
};
use crate::list_row::{GlyphListRowView, GlyphRowFill, GlyphRowSelected, glyph_list_row};
use crate::press::presses;
use crate::section_header::section_header;
use crate::slot::reconcile_view_slot;

/// Default list pane width, logical px.
const DEFAULT_LIST_WIDTH: f64 = 240.0;
/// Default width at which both panes show, logical px.
const DEFAULT_BREAKPOINT: f64 = 640.0;
/// Horizontal padding around the list, logical px.
const LIST_PAD_X: f64 = 16.0;
/// Vertical padding around the list, logical px.
const LIST_PAD_Y: f64 = 10.0;
/// Gap between two list entries, logical px.
const ROW_GAP: f64 = 2.0;
/// Height of the single-pane back row, logical px.
const BACK_HEIGHT: f64 = 44.0;
/// Horizontal padding inside the back row's hit rect, logical px.
const BACK_PAD_X: f64 = 16.0;
/// The back row's label.
const BACK_LABEL: &str = "\u{2039} Back";
/// Width used when the incoming constraint is unbounded.
const FALLBACK_WIDTH: f64 = 720.0;
/// Height used when the incoming constraint is unbounded.
const FALLBACK_HEIGHT: f64 = 480.0;
/// The slot of the back node among this widget's own semantics nodes.
const BACK_SLOT: u16 = 0;

/// A view-held, typed selection callback.
type OnSelect<State> = Rc<dyn Fn(&mut State, usize)>;
/// A view-held, typed back callback.
type OnBack<State> = Rc<dyn Fn(&mut State)>;

/// One entry of the section list. See [`pane_section`].
#[derive(Clone)]
pub struct PaneSection {
    title: String,
    group: Option<String>,
    glyph: Option<String>,
    icon: Option<IconData>,
    detail: Option<String>,
    badge: Option<String>,
}

/// Describe one section titled `title`. Chain the builders below.
pub fn pane_section(title: impl Into<String>) -> PaneSection {
    PaneSection {
        title: title.into(),
        group: None,
        glyph: None,
        icon: None,
        detail: None,
        badge: None,
    }
}

impl PaneSection {
    /// List the section under the caption `group`. Sections sharing a group
    /// are gathered under one caption, groups in first-seen order.
    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// A leading glyph character.
    pub fn glyph(mut self, glyph: impl Into<String>) -> Self {
        self.glyph = Some(glyph.into());
        self
    }

    /// A leading icon (wins over [`glyph`](Self::glyph)).
    pub fn icon(mut self, icon: impl Into<IconData>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Dim trailing text.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// A trailing badge.
    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }
}

/// A declarative two-pane settings layout. See the [module docs](self).
pub struct GlyphTwoPaneView<State: 'static> {
    sections: Vec<PaneSection>,
    detail: AnyView<State>,
    selected: Option<usize>,
    on_select: Option<OnSelect<State>>,
    on_back: Option<OnBack<State>>,
    list_width: f64,
    breakpoint: f64,
    list_header: Option<AnyView<State>>,
    list_footer: Option<AnyView<State>>,
    detail_header: Option<AnyView<State>>,
    empty_detail: Option<AnyView<State>>,
    row_fill: GlyphRowFill,
    row_corner_radius: f64,
    row_selected_style: GlyphRowSelected,
}

/// Create a two-pane layout over `sections` showing `detail` for the selected
/// one. The app builds `detail` for the section it selected.
pub fn glyph_two_pane<State: 'static>(
    sections: Vec<PaneSection>,
    detail: impl View<State>,
) -> GlyphTwoPaneView<State> {
    GlyphTwoPaneView {
        sections,
        detail: AnyView::new(detail),
        selected: None,
        on_select: None,
        on_back: None,
        list_width: DEFAULT_LIST_WIDTH,
        breakpoint: DEFAULT_BREAKPOINT,
        list_header: None,
        list_footer: None,
        detail_header: None,
        empty_detail: None,
        row_fill: GlyphRowFill::default(),
        row_corner_radius: 0.0,
        row_selected_style: GlyphRowSelected::default(),
    }
}

impl<State: 'static> GlyphTwoPaneView<State> {
    /// The selected section (controlled). `None`, or an index past the end,
    /// means nothing is selected.
    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    /// Fire `on_select(state, index)` when a row is tapped or the keyboard
    /// moves the selection. The widget never changes the selection itself.
    pub fn on_select(mut self, on_select: impl Fn(&mut State, usize) + 'static) -> Self {
        self.on_select = Some(Rc::new(on_select));
        self
    }

    /// Fire `on_back(state)` from the single-pane detail's back row (and
    /// Escape); the app clears its selection.
    pub fn on_back(mut self, on_back: impl Fn(&mut State) + 'static) -> Self {
        self.on_back = Some(Rc::new(on_back));
        self
    }

    /// The list pane's width when both panes show. Default 240.
    pub fn list_width(mut self, width: f64) -> Self {
        self.list_width = width;
        self
    }

    /// The width at or above which both panes show. Default 640.
    pub fn breakpoint(mut self, breakpoint: f64) -> Self {
        self.breakpoint = breakpoint;
        self
    }

    /// A fixed row above the list.
    pub fn list_header(mut self, view: impl View<State>) -> Self {
        self.list_header = Some(AnyView::new(view));
        self
    }

    /// A view pinned at the bottom of the list pane, full pane width, at its
    /// natural height. The list gets the height left under the header and above
    /// it; on a pane too short for both, the footer gets what the header leaves.
    pub fn list_footer(mut self, view: impl View<State>) -> Self {
        self.list_footer = Some(AnyView::new(view));
        self
    }

    /// What every section row paints behind its content. See
    /// [`GlyphListRowView::fill`].
    pub fn row_fill(mut self, fill: GlyphRowFill) -> Self {
        self.row_fill = fill;
        self
    }

    /// Every section row's corner radius, logical px. See
    /// [`GlyphListRowView::corner_radius`].
    pub fn row_corner_radius(mut self, radius: f64) -> Self {
        self.row_corner_radius = radius;
        self
    }

    /// How the selected section's row shows it. See
    /// [`GlyphListRowView::selected_style`].
    pub fn row_selected_style(mut self, style: GlyphRowSelected) -> Self {
        self.row_selected_style = style;
        self
    }

    /// A fixed row above the detail (shown with a selected section).
    pub fn detail_header(mut self, view: impl View<State>) -> Self {
        self.detail_header = Some(AnyView::new(view));
        self
    }

    /// What the detail side shows in two-pane mode while nothing is selected.
    pub fn empty_detail(mut self, view: impl View<State>) -> Self {
        self.empty_detail = Some(AnyView::new(view));
        self
    }

    /// The selection when it names a section.
    fn effective_selected(&self) -> Option<usize> {
        self.selected.filter(|&i| i < self.sections.len())
    }

    /// Section indexes in listed order: grouped sections gathered under their
    /// caption, groups in first-seen order (ungrouped sections form one
    /// caption-less group at their first-seen place).
    fn groups(&self) -> Vec<(Option<&str>, Vec<usize>)> {
        let mut groups: Vec<(Option<&str>, Vec<usize>)> = Vec::new();
        for (i, s) in self.sections.iter().enumerate() {
            let key = s.group.as_deref();
            match groups.iter_mut().find(|(g, _)| *g == key) {
                Some((_, idx)) => idx.push(i),
                None => groups.push((key, vec![i])),
            }
        }
        groups
    }

    fn order(&self) -> Vec<usize> {
        self.groups().into_iter().flat_map(|(_, i)| i).collect()
    }

    /// The scrolling list: captions and rows in a padded column.
    fn list_view(&self) -> AnyView<State> {
        let selected = self.effective_selected();
        let mut col = column::<State>().gap(ROW_GAP);
        for (group, indexes) in self.groups() {
            if let Some(group) = group {
                col = col.child(section_header::<State>(group));
            }
            for i in indexes {
                col = col.child(self.row(i, selected == Some(i)));
            }
        }
        AnyView::new(scroll_view(Padding(
            EdgeInsets::symmetric(LIST_PAD_X, LIST_PAD_Y),
            col,
        )))
    }

    fn row(&self, i: usize, selected: bool) -> GlyphListRowView<State> {
        let s = &self.sections[i];
        let mut row = glyph_list_row::<State>(s.title.clone())
            .selected(selected)
            .divider(false)
            .fill(self.row_fill)
            .corner_radius(self.row_corner_radius)
            .selected_style(self.row_selected_style);
        if let Some(data) = &s.icon {
            row = row.leading(icon(data.clone()));
        } else if let Some(glyph) = &s.glyph {
            row = row.leading(text(glyph.clone()));
        }
        if let Some(detail) = &s.detail {
            row = row.meta(detail.clone());
        }
        if let Some(label) = &s.badge {
            row = row.trailing(badge(label.clone(), BadgeVariant::Accent));
        }
        if let Some(cb) = &self.on_select {
            let cb = cb.clone();
            row = row.on_press(move |state: &mut State| cb(state, i));
        }
        row
    }
}

/// Which panes the last layout showed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Both side by side.
    Wide,
    /// Narrow, nothing selected: the list.
    List,
    /// Narrow, a section selected: the detail.
    Detail,
}

/// The retained widget for a [`GlyphTwoPaneView`].
pub struct GlyphTwoPaneWidget {
    list: ChildPod,
    detail: ChildPod,
    list_header: Option<ChildPod>,
    list_footer: Option<ChildPod>,
    detail_header: Option<ChildPod>,
    empty_detail: Option<ChildPod>,
    titles: Vec<String>,
    /// Section indexes in listed order (keyboard order).
    order: Vec<usize>,
    selected: Option<usize>,
    on_select: Option<ErasedArgCallback<usize>>,
    on_back: Option<ErasedCallback>,
    list_width: f64,
    breakpoint: f64,
    back_label: GlyphLabel,
    back_label_size: Size,
    /// The mode of the last layout.
    mode: Mode,
    size: Size,
    /// The list pane's width of the last two-pane layout (the hairline's x).
    split_x: f64,
    /// The back row's hit rect, local, of the last single-pane detail layout.
    back_rect: Rect,
    /// Whether the back row shows its wash (armed, pointer inside).
    back_pressed: bool,
    /// Whether the back row holds the active gesture.
    back_captured: bool,
    /// Per pod slot (see [`GlyphTwoPaneWidget::slots_mut`]): layout found the
    /// pane hidden while it held a gesture, so the next event ends it first.
    cancel_pending: [bool; SLOTS],
    /// The row the last key asked for, until the next rebuild confirms the
    /// selection: keys before then step from it, not from `selected`.
    key_cursor: Option<usize>,
}

/// Pod slots: list header, list, list footer, detail header, detail, empty
/// detail.
const SLOTS: usize = 6;

impl<State: 'static> View<State> for GlyphTwoPaneView<State> {
    type Element = GlyphTwoPaneWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphTwoPaneWidget {
        let build =
            |v: &AnyView<State>, ctx: &mut BuildCtx<'_>| frust::authoring::build_child(v, ctx);
        GlyphTwoPaneWidget {
            list: build(&self.list_view(), ctx),
            detail: build(&self.detail, ctx),
            list_header: self.list_header.as_ref().map(|v| build(v, ctx)),
            list_footer: self.list_footer.as_ref().map(|v| build(v, ctx)),
            detail_header: self.detail_header.as_ref().map(|v| build(v, ctx)),
            empty_detail: self.empty_detail.as_ref().map(|v| build(v, ctx)),
            titles: self.sections.iter().map(|s| s.title.clone()).collect(),
            order: self.order(),
            selected: self.effective_selected(),
            on_select: self
                .on_select
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            on_back: self.on_back.as_ref().map(frust::authoring::erase_callback),
            list_width: self.list_width,
            breakpoint: self.breakpoint,
            back_label: GlyphLabel::new(BACK_LABEL),
            back_label_size: Size::ZERO,
            mode: Mode::Wide,
            size: Size::ZERO,
            split_x: 0.0,
            back_rect: Rect::ZERO,
            back_pressed: false,
            back_captured: false,
            cancel_pending: [false; SLOTS],
            key_cursor: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphTwoPaneWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        flags |= frust::authoring::rebuild_child(
            &prev.list_view(),
            &self.list_view(),
            &mut element.list,
            ctx,
        );
        flags |=
            frust::authoring::rebuild_child(&prev.detail, &self.detail, &mut element.detail, ctx);
        flags |= reconcile_view_slot(
            prev.list_header.as_ref(),
            self.list_header.as_ref(),
            &mut element.list_header,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.list_footer.as_ref(),
            self.list_footer.as_ref(),
            &mut element.list_footer,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.detail_header.as_ref(),
            self.detail_header.as_ref(),
            &mut element.detail_header,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.empty_detail.as_ref(),
            self.empty_detail.as_ref(),
            &mut element.empty_detail,
            ctx,
        );

        // Everything layout reads signals layout when it changes: the mode
        // (selection, breakpoint), the pane widths, the section set.
        let titles: Vec<String> = self.sections.iter().map(|s| s.title.clone()).collect();
        let selected = self.effective_selected();
        if element.selected != selected
            || element.list_width != self.list_width
            || element.breakpoint != self.breakpoint
            || element.titles != titles
        {
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        element.selected = selected;
        // The rebuild confirmed the selection: keys step from it again.
        element.key_cursor = None;
        element.list_width = self.list_width;
        element.breakpoint = self.breakpoint;
        element.titles = titles;
        element.order = self.order();

        // Losing `on_back` mid-gesture drops the armed press with it.
        if self.on_back.is_none() && (element.back_captured || element.back_pressed) {
            element.back_captured = false;
            element.back_pressed = false;
            flags |= ChangeFlags::PAINT;
        }
        // Closures are not comparable: always reinstall the adapters.
        element.on_select = self
            .on_select
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        element.on_back = self.on_back.as_ref().map(frust::authoring::erase_callback);
        flags
    }

    fn teardown(&self, element: &mut GlyphTwoPaneWidget, ctx: &mut BuildCtx<'_>) {
        frust::authoring::teardown_child(&self.list_view(), &mut element.list, ctx);
        frust::authoring::teardown_child(&self.detail, &mut element.detail, ctx);
        if let (Some(v), Some(p)) = (&self.list_header, element.list_header.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (&self.list_footer, element.list_footer.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (&self.detail_header, element.detail_header.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
        if let (Some(v), Some(p)) = (&self.empty_detail, element.empty_detail.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
    }
}

impl GlyphTwoPaneWidget {
    fn list_visible(&self) -> bool {
        self.mode != Mode::Detail
    }

    fn detail_visible(&self) -> bool {
        self.mode != Mode::List && self.selected.is_some()
    }

    fn empty_visible(&self) -> bool {
        self.mode == Mode::Wide && self.selected.is_none()
    }

    fn back_visible(&self) -> bool {
        self.mode == Mode::Detail && self.on_back.is_some()
    }

    /// The pods that currently take part, in paint order.
    fn visible_pods(&self) -> Vec<&ChildPod> {
        let mut v = Vec::new();
        if self.list_visible() {
            v.extend(self.list_header.iter());
            v.push(&self.list);
            v.extend(self.list_footer.iter());
        }
        if self.detail_visible() {
            v.extend(self.detail_header.iter());
            v.push(&self.detail);
        }
        if self.empty_visible() {
            v.extend(self.empty_detail.iter());
        }
        v
    }

    /// [`visible_pods`](Self::visible_pods), mutably.
    fn visible_pods_mut(&mut self) -> Vec<&mut ChildPod> {
        let (list, detail, empty) = (
            self.list_visible(),
            self.detail_visible(),
            self.empty_visible(),
        );
        let mut v = Vec::new();
        if list {
            v.extend(self.list_header.iter_mut());
            v.push(&mut self.list);
            v.extend(self.list_footer.iter_mut());
        }
        if detail {
            v.extend(self.detail_header.iter_mut());
            v.push(&mut self.detail);
        }
        if empty {
            v.extend(self.empty_detail.iter_mut());
        }
        v
    }

    /// Every pod by slot (`None` for an absent optional pod).
    fn slots_mut(&mut self) -> [Option<&mut ChildPod>; SLOTS] {
        [
            self.list_header.as_mut(),
            Some(&mut self.list),
            self.list_footer.as_mut(),
            self.detail_header.as_mut(),
            Some(&mut self.detail),
            self.empty_detail.as_mut(),
        ]
    }

    /// Which slots the current mode shows.
    fn shown_slots(&self) -> [bool; SLOTS] {
        let (l, d, e) = (
            self.list_visible(),
            self.detail_visible(),
            self.empty_visible(),
        );
        [l, l, l, d, d, e]
    }

    /// End any gesture a pane holds while it is hidden, or was hidden since
    /// its gesture began (layout recorded that in `cancel_pending`): a pointer
    /// Cancel reaches its subtree so inner controls drop their pressed state,
    /// and the pane's own active flag is cleared. Runs before any routing.
    fn end_stale_gestures(&mut self, ctx: &mut EventCtx) {
        let shown = self.shown_slots();
        let pending = std::mem::take(&mut self.cancel_pending);
        let cancel = InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Cancel,
            position: Point::ZERO,
            button: PointerButton::Primary,
        });
        let mut ended = false;
        for (slot, pod) in self.slots_mut().into_iter().enumerate() {
            let Some(pod) = pod else { continue };
            if pod.is_active() && (pending[slot] || !shown[slot]) {
                frust::authoring::route_event_single(pod, ctx, &cancel);
                pod.set_active(false);
                ended = true;
            }
        }
        if ended {
            ctx.request_redraw();
        }
    }

    /// Every owned pod, shown or not (broadcasts and the visitor).
    fn all_pods_mut(&mut self) -> impl Iterator<Item = &mut ChildPod> {
        self.list_header
            .iter_mut()
            .chain(std::iter::once(&mut self.list))
            .chain(self.list_footer.iter_mut())
            .chain(self.detail_header.iter_mut())
            .chain(std::iter::once(&mut self.detail))
            .chain(self.empty_detail.iter_mut())
    }

    fn holds_focus(&self) -> bool {
        self.visible_pods().iter().any(|p| p.holds_live_focus())
    }

    fn go_back(&mut self, ctx: &mut EventCtx) {
        if let Some(cb) = self.on_back.as_mut() {
            cb(ctx);
        }
        ctx.request_redraw();
    }

    fn select(&mut self, ctx: &mut EventCtx, index: usize) {
        if let Some(cb) = self.on_select.as_mut() {
            cb(ctx, index);
        }
        ctx.request_redraw();
    }

    /// A key while the widget itself holds focus. Both panes' controls had
    /// their turn already; the list keys apply wherever the list is the thing
    /// the pointer could reach.
    fn key(&mut self, ctx: &mut EventCtx, key: &KeyEvent) -> EventResult {
        if key.modifiers != Modifiers::default() {
            return EventResult::Ignored;
        }
        let Key::Named(named) = &key.key else {
            return EventResult::Ignored;
        };
        if !self.list_visible() {
            // Detail mode: the list is not there to move through.
            return if *named == NamedKey::Escape && self.on_back.is_some() {
                self.go_back(ctx);
                EventResult::Handled
            } else {
                EventResult::Ignored
            };
        }
        let (Some(&first), Some(&last)) = (self.order.first(), self.order.last()) else {
            return EventResult::Ignored;
        };
        let current = self.key_cursor.or(self.selected);
        let pos = current.and_then(|s| self.order.iter().position(|&i| i == s));
        let target = match named {
            NamedKey::ArrowDown => {
                pos.map_or(first, |p| self.order[(p + 1).min(self.order.len() - 1)])
            }
            NamedKey::ArrowUp => pos.map_or(last, |p| self.order[p.saturating_sub(1)]),
            NamedKey::Home => first,
            NamedKey::End => last,
            _ => return EventResult::Ignored,
        };
        // An arrow at either end is still answered, so it never scrolls an
        // ancestor.
        if current != Some(target) {
            self.select(ctx, target);
        }
        self.key_cursor = Some(target);
        EventResult::Handled
    }

    /// The back row's own press machine.
    fn back_pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> Option<EventResult> {
        if self.back_captured {
            return Some(match p.phase {
                PointerPhase::Down => EventResult::Handled,
                PointerPhase::Move => {
                    let inside = self.back_rect.contains(p.position);
                    if inside != self.back_pressed {
                        self.back_pressed = inside;
                        ctx.request_redraw();
                    }
                    EventResult::Handled
                }
                PointerPhase::Up => {
                    self.back_captured = false;
                    self.back_pressed = false;
                    if self.back_rect.contains(p.position) && self.back_visible() {
                        self.go_back(ctx);
                    }
                    ctx.request_redraw();
                    EventResult::Handled
                }
                PointerPhase::Cancel => {
                    self.back_captured = false;
                    self.back_pressed = false;
                    ctx.request_redraw();
                    EventResult::Handled
                }
            });
        }
        if p.phase == PointerPhase::Down
            && presses(p)
            && self.back_visible()
            && self.back_rect.contains(p.position)
        {
            self.back_pressed = true;
            self.back_captured = true;
            ctx.capture_pointer();
            ctx.request_redraw();
            return Some(EventResult::Handled);
        }
        None
    }

    fn layout_list_pane(&mut self, ctx: &mut LayoutCtx, x: f64, w: f64, h: f64) {
        let mut y = 0.0;
        if let Some(header) = self.list_header.as_mut() {
            let s = header.layout_child(
                ctx,
                &BoxConstraints::new(Size::new(w, 0.0), Size::new(w, h)),
            );
            header.set_origin(Point::new(x, 0.0));
            y = s.height;
        }
        let mut footer_height = 0.0;
        if let Some(footer) = self.list_footer.as_mut() {
            let s = footer.layout_child(
                ctx,
                &BoxConstraints::new(Size::new(w, 0.0), Size::new(w, (h - y).max(0.0))),
            );
            footer.set_origin(Point::new(x, (h - s.height).max(y)));
            footer_height = s.height;
        }
        let list_height = (h - y - footer_height).max(0.0);
        self.list
            .layout_child(ctx, &BoxConstraints::tight(Size::new(w, list_height)));
        self.list.set_origin(Point::new(x, y));
    }

    fn layout_detail_pane(
        &mut self,
        ctx: &mut LayoutCtx,
        x: f64,
        w: f64,
        h: f64,
        back: bool,
        style: &frust::authoring::text::TextStyle,
    ) {
        let mut y = 0.0;
        if back {
            self.back_label_size = self.back_label.layout(ctx, style, None);
            self.back_rect = Rect::new(
                x,
                0.0,
                (x + self.back_label_size.width + BACK_PAD_X * 2.0).min(x + w),
                BACK_HEIGHT.min(h),
            );
            y = BACK_HEIGHT.min(h);
        } else {
            self.back_rect = Rect::ZERO;
        }
        if self.selected.is_some() {
            if let Some(header) = self.detail_header.as_mut() {
                let s = header.layout_child(
                    ctx,
                    &BoxConstraints::new(Size::new(w, 0.0), Size::new(w, (h - y).max(0.0))),
                );
                header.set_origin(Point::new(x, y));
                y += s.height;
            }
            self.detail
                .layout_child(ctx, &BoxConstraints::tight(Size::new(w, (h - y).max(0.0))));
            self.detail.set_origin(Point::new(x, y));
        } else if let Some(empty) = self.empty_detail.as_mut() {
            empty.layout_child(ctx, &BoxConstraints::tight(Size::new(w, (h - y).max(0.0))));
            empty.set_origin(Point::new(x, y));
        }
    }
}

impl Widget for GlyphTwoPaneWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let back_style = {
            let theme = Theme::from_layout_ctx(ctx);
            let (_, _, _, _, accent, _, _) = resolve_colors(theme);
            title_style(theme, accent)
        };
        let max = bc.max();
        let width = if max.width.is_finite() {
            max.width
        } else {
            FALLBACK_WIDTH
        };
        let height = if max.height.is_finite() {
            max.height
        } else {
            FALLBACK_HEIGHT
        };
        let size = bc.constrain(Size::new(width, height));
        self.size = size;
        let (w, h) = (size.width, size.height);

        self.mode = if w >= self.breakpoint {
            Mode::Wide
        } else if self.selected.is_some() {
            Mode::Detail
        } else {
            Mode::List
        };
        // A pane that just left the visible set while holding a gesture cannot
        // be cancelled from layout (no event dispatch here): record it, and
        // the next event ends it before any routing.
        let shown = self.shown_slots();
        let mut pending = self.cancel_pending;
        for (slot, pod) in self.slots_mut().into_iter().enumerate() {
            if !shown[slot] && pod.is_some_and(|p| p.is_active()) {
                pending[slot] = true;
            }
        }
        self.cancel_pending = pending;
        // The widget's own held back press dies with the affordance.
        if !self.back_visible() && (self.back_captured || self.back_pressed) {
            self.back_captured = false;
            self.back_pressed = false;
        }
        match self.mode {
            Mode::Wide => {
                let list_w = self.list_width.clamp(0.0, (w - DIVIDER_WIDTH).max(0.0));
                self.split_x = list_w;
                self.layout_list_pane(ctx, 0.0, list_w, h);
                let x = list_w + DIVIDER_WIDTH;
                self.layout_detail_pane(ctx, x, (w - x).max(0.0), h, false, &back_style);
            }
            Mode::List => self.layout_list_pane(ctx, 0.0, w, h),
            Mode::Detail => {
                let back = self.on_back.is_some();
                self.layout_detail_pane(ctx, 0.0, w, h, back, &back_style);
            }
        }
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (_, _, divider, _, _, _, _) = resolve_colors(theme);
        let press_base = resolve_press_base(theme);
        let o = ctx.origin();
        let size = ctx.size();

        for pod in self.visible_pods_mut() {
            pod.paint_child(ctx, scene);
        }
        if self.mode == Mode::Wide {
            let x = o.x + self.split_x + DIVIDER_WIDTH / 2.0;
            scene.stroke_line(
                Point::new(x, o.y),
                Point::new(x, o.y + size.height),
                DIVIDER_WIDTH,
                divider,
            );
        }
        if self.back_visible() {
            let r = self.back_rect;
            if self.back_pressed {
                scene.fill_rect(
                    o + r.origin().to_vec2(),
                    r.size(),
                    with_alpha(press_base, PRESS_WASH_ALPHA),
                );
            }
            let at = Vec2::new(
                r.x0 + BACK_PAD_X,
                r.y0 + (r.height() - self.back_label_size.height) / 2.0,
            );
            self.back_label.paint(o + at, scene);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.end_stale_gestures(ctx);
        // Broadcasts reach every pod, shown or not; a routed accessibility
        // click on the back node is the widget's own.
        if event.is_broadcast() {
            for pod in self.all_pods_mut() {
                frust::authoring::route_event_single(pod, ctx, event);
            }
            if let InputEvent::Semantics(routed) = event
                && routed.action == Action::Click
                && ctx.semantics_slot() == Some(BACK_SLOT)
                && self.back_visible()
            {
                self.go_back(ctx);
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        // Keys: only a pane that is showing sees them, a focused control
        // first, then the widget's own selection keys.
        if event.is_focus_routed() {
            let child_focused = self.holds_focus();
            for pod in self.visible_pods_mut() {
                if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                    return EventResult::Handled;
                }
            }
            return match event {
                InputEvent::Key(key) if ctx.has_focus() && !child_focused => self.key(ctx, key),
                _ => EventResult::Ignored,
            };
        }

        if let InputEvent::Pointer(p) = event {
            if let Some(result) = self.back_pointer(ctx, p) {
                return result;
            }
            // A mouse press in the list takes focus (a touch tap leaves a
            // focused field its session); the row still gets the press.
            if p.phase == PointerPhase::Down
                && presses(p)
                && self.list_visible()
                && ctx.pointer_id().source == PointerSource::Mouse
                && p.position.x < self.list_right()
            {
                ctx.request_focus();
            }
        }

        // A gesture a pane's child holds goes to that child alone.
        let mut pods = self.visible_pods_mut();
        if let Some(active) = pods.iter_mut().find(|p| p.is_active()) {
            return frust::authoring::route_event_single(active, ctx, event);
        }
        for pod in pods.iter_mut().rev() {
            if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                return EventResult::Handled;
            }
        }
        EventResult::Ignored
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let focus_here = ctx.has_focus() && !self.holds_focus();
        // The back node comes first: it is slot `BACK_SLOT`.
        if self.back_visible() {
            let r = self.back_rect;
            ctx.push_node(Role::Button, |node| {
                node.set_label("Back");
                node.add_action(Action::Click);
                // Bounds are the node's hit rect, not the whole widget.
                if let Some(mut b) = node.bounds() {
                    let (x, y) = (b.x0, b.y0);
                    b.x0 = x + r.x0;
                    b.y0 = y + r.y0;
                    b.x1 = x + r.x1;
                    b.y1 = y + r.y1;
                    node.set_bounds(b);
                }
            });
        }
        if self.list_visible() {
            if let Some(p) = &self.list_header {
                p.semantics_child(ctx);
            }
            let list = ctx.push_container(Role::List, |_| {}, |ctx| self.list.semantics_child(ctx));
            if focus_here {
                ctx.set_focused(list);
            }
            if let Some(p) = &self.list_footer {
                p.semantics_child(ctx);
            }
        }
        if self.detail_visible() {
            let title = self.selected.and_then(|i| self.titles.get(i));
            ctx.push_container(
                Role::Region,
                |node| {
                    if let Some(t) = title {
                        node.set_label(t.as_str());
                    }
                },
                |ctx| {
                    if let Some(p) = &self.detail_header {
                        p.semantics_child(ctx);
                    }
                    self.detail.semantics_child(ctx);
                },
            );
        } else if self.empty_visible()
            && let Some(p) = &self.empty_detail
        {
            p.semantics_child(ctx);
        }
    }

    /// One Tab stop while there is anything to select.
    fn is_focusable(&self) -> bool {
        !self.order.is_empty()
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for pod in self
            .list_header
            .iter()
            .chain(std::iter::once(&self.list))
            .chain(self.list_footer.iter())
            .chain(self.detail_header.iter())
            .chain(std::iter::once(&self.detail))
            .chain(self.empty_detail.iter())
        {
            visitor(pod);
        }
    }
}

impl GlyphTwoPaneWidget {
    /// The x the list pane ends at in the current mode.
    fn list_right(&self) -> f64 {
        if self.mode == Mode::Wide {
            self.split_x
        } else {
            self.size.width
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::SizedBox;
    use frust::authoring::PointerButton;
    use frust::authoring::text::TextContext;
    use frust_core::{DiscardScene, FrameTime, RenderRoot};
    use peniko::{Brush, Color};
    use std::any::Any;
    use std::cell::Cell;

    /// Select events log their index; a back logs `BACK`.
    type Log = Vec<i32>;
    const BACK: i32 = -1;

    #[derive(Default)]
    struct Recorder {
        /// `(p0, p1, width, colour)` of every stroked line.
        strokes: Vec<(Point, Point, f64, Color)>,
        fills: Vec<(Point, Size, Color)>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.fills.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, w: f64, c: Color) {
            self.strokes.push((p0, p1, w, c));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
    }

    fn sections() -> Vec<PaneSection> {
        vec![
            pane_section("General").glyph("g"),
            pane_section("Network").glyph("n").detail("wifi"),
            pane_section("About").glyph("a").badge("1"),
        ]
    }

    fn pane(selected: Option<usize>) -> GlyphTwoPaneView<Log> {
        glyph_two_pane(sections(), SizedBox::<Log>(None, None))
            .selected(selected)
            .on_select(|s: &mut Log, i| s.push(i as i32))
            .on_back(|s: &mut Log| s.push(BACK))
    }

    fn build(view: &GlyphTwoPaneView<Log>) -> GlyphTwoPaneWidget {
        let mut counter = 0u64;
        View::<Log>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn rebuild(
        next: &GlyphTwoPaneView<Log>,
        prev: &GlyphTwoPaneView<Log>,
        w: &mut GlyphTwoPaneWidget,
    ) -> ChangeFlags {
        let mut counter = 0u64;
        View::<Log>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
    }

    fn layout_in(w: &mut GlyphTwoPaneWidget, max: Size, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(&mut lctx, &BoxConstraints::loose(max))
    }

    fn wide(w: &mut GlyphTwoPaneWidget) -> Size {
        layout_in(w, Size::new(900.0, 600.0), None)
    }

    fn narrow(w: &mut GlyphTwoPaneWidget) -> Size {
        layout_in(w, Size::new(400.0, 600.0), None)
    }

    fn paint(w: &mut GlyphTwoPaneWidget, size: Size, theme: Option<&Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut pctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut pctx, &mut rec);
        rec
    }

    fn ptr(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button: PointerButton::Primary,
        })
    }

    fn dispatch(w: &mut GlyphTwoPaneWidget, events: &[InputEvent]) -> Log {
        let mut log = Log::new();
        let size = w.size;
        let sa: &mut dyn Any = &mut log;
        let mut ctx = EventCtx::new(sa, Point::ZERO, size);
        for e in events {
            w.event(&mut ctx, e);
        }
        log
    }

    fn tap(w: &mut GlyphTwoPaneWidget, at: Point) -> Log {
        dispatch(w, &[ptr(PointerPhase::Down, at), ptr(PointerPhase::Up, at)])
    }

    fn key(named: NamedKey) -> InputEvent {
        InputEvent::Key(KeyEvent {
            key: Key::Named(named),
            modifiers: Modifiers::default(),
            repeat: false,
        })
    }

    /// A root over `pane_for(state)`: the selection is the last log entry.
    fn pane_for(s: &mut Log) -> GlyphTwoPaneView<Log> {
        let selected = match s.last() {
            Some(&i) if i >= 0 => Some(i as usize),
            _ => None,
        };
        pane(selected)
    }

    fn root_at(width: f64) -> (RenderRoot<Log, GlyphTwoPaneView<Log>>, Log) {
        let mut root: RenderRoot<Log, GlyphTwoPaneView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = pane_for;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(width, 600.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
        (root, state)
    }

    /// Re-run the app logic and the frame after an event changed `state`.
    fn refresh(root: &mut RenderRoot<Log, GlyphTwoPaneView<Log>>, state: &mut Log, width: f64) {
        let mut logic = pane_for;
        root.rebuild(&mut logic, state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(width, 600.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);
    }

    fn semantics_of(
        root: &RenderRoot<Log, GlyphTwoPaneView<Log>>,
    ) -> frust::authoring::SemanticsUpdate {
        root.semantics()
    }

    #[test]
    fn two_panes_split_at_the_list_width_with_a_hairline() {
        let mut w = build(&pane(Some(1)));
        let size = wide(&mut w);
        assert_eq!(size, Size::new(900.0, 600.0));
        assert_eq!(w.mode, Mode::Wide);
        assert_eq!(w.list.origin(), Point::ZERO);
        assert_eq!(w.list.size(), Size::new(DEFAULT_LIST_WIDTH, 600.0));
        assert_eq!(
            w.detail.origin(),
            Point::new(DEFAULT_LIST_WIDTH + DIVIDER_WIDTH, 0.0)
        );
        assert_eq!(
            w.detail.size(),
            Size::new(900.0 - DEFAULT_LIST_WIDTH - DIVIDER_WIDTH, 600.0)
        );

        let rec = paint(&mut w, size, None);
        let (_, _, divider, _, _, _, _) = resolve_colors(None);
        let hairline: Vec<_> = rec.strokes.iter().filter(|s| s.3 == divider).collect();
        assert_eq!(hairline.len(), 1);
        assert_eq!(
            hairline[0].0.x,
            DEFAULT_LIST_WIDTH + DIVIDER_WIDTH / 2.0,
            "between the panes"
        );
        assert_eq!(hairline[0].1.y - hairline[0].0.y, 600.0);

        // A custom list width moves it.
        let mut w = build(&pane(Some(1)).list_width(300.0));
        wide(&mut w);
        assert_eq!(w.detail.origin().x, 300.0 + DIVIDER_WIDTH);
    }

    #[test]
    fn narrow_with_no_selection_shows_only_the_list() {
        let mut w = build(&pane(None));
        let size = narrow(&mut w);
        assert_eq!(w.mode, Mode::List);
        assert_eq!(w.list.size(), size);
        let rec = paint(&mut w, size, None);
        let (_, _, divider, _, _, _, _) = resolve_colors(None);
        assert!(rec.strokes.iter().all(|s| s.3 != divider), "no hairline");
        assert!(!w.back_visible());
        // The hidden detail is never laid out.
        assert_eq!(w.detail.size(), Size::ZERO);
    }

    #[test]
    fn narrow_with_a_selection_shows_the_detail_under_a_back_row() {
        let mut w = build(&pane(Some(2)));
        let size = narrow(&mut w);
        assert_eq!(w.mode, Mode::Detail);
        assert!(w.back_visible());
        assert_eq!(w.back_rect.y0, 0.0);
        assert_eq!(w.back_rect.height(), BACK_HEIGHT);
        assert_eq!(w.detail.origin(), Point::new(0.0, BACK_HEIGHT));
        assert_eq!(w.detail.size(), Size::new(size.width, 600.0 - BACK_HEIGHT));
        assert_eq!(w.list.size(), Size::ZERO, "the list is not laid out");
    }

    #[test]
    fn a_row_tap_fires_on_select_and_the_back_row_fires_on_back() {
        let mut w = build(&pane(None));
        wide(&mut w);
        // The first row sits under the list's top padding.
        let log = tap(&mut w, Point::new(100.0, LIST_PAD_Y + 20.0));
        assert_eq!(log, vec![0]);
        assert_eq!(
            w.selected, None,
            "controlled: the widget never self-selects"
        );

        let mut w = build(&pane(Some(1)));
        narrow(&mut w);
        let at = w.back_rect.center();
        assert_eq!(tap(&mut w, at), vec![BACK]);
        // A release away from the row fires nothing.
        let log = dispatch(
            &mut w,
            &[
                ptr(PointerPhase::Down, at),
                ptr(PointerPhase::Move, Point::new(at.x, 300.0)),
                ptr(PointerPhase::Up, Point::new(at.x, 300.0)),
            ],
        );
        assert!(log.is_empty());
        assert!(!w.back_captured && !w.back_pressed);
        // A press in the detail area (below the back row) is not the back row.
        assert!(tap(&mut w, Point::new(200.0, 300.0)).is_empty());
    }

    #[test]
    fn a_secondary_press_on_the_back_row_arms_nothing() {
        let mut w = build(&pane(Some(1)));
        narrow(&mut w);
        let secondary = InputEvent::Pointer(frust_core::PointerEvent {
            phase: PointerPhase::Down,
            position: w.back_rect.center(),
            button: PointerButton::Secondary,
        });
        assert!(dispatch(&mut w, &[secondary]).is_empty());
        assert!(!w.back_captured);
    }

    fn heading_labels(update: &frust::authoring::SemanticsUpdate) -> Vec<String> {
        update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Heading)
            .filter_map(|(_, n)| n.label().map(str::to_owned))
            .collect()
    }

    #[test]
    fn groups_list_under_captions_in_first_seen_order() {
        fn logic(_: &mut Log) -> GlyphTwoPaneView<Log> {
            glyph_two_pane(
                vec![
                    pane_section("Wifi").group("Network"),
                    pane_section("Theme").group("Look"),
                    pane_section("VPN").group("Network"),
                    pane_section("Fonts").group("Look"),
                ],
                SizedBox::<Log>(None, None),
            )
        }
        let mut root: RenderRoot<Log, GlyphTwoPaneView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = logic;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(900.0, 800.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        assert_eq!(heading_labels(&update), vec!["Network", "Look"]);

        // The keyboard order follows the listing: Wifi, VPN, Theme, Fonts.
        let view = glyph_two_pane(
            vec![
                pane_section("Wifi").group("Network"),
                pane_section("Theme").group("Look"),
                pane_section("VPN").group("Network"),
                pane_section("Fonts").group("Look"),
            ],
            SizedBox::<Log>(None, None),
        );
        assert_eq!(view.order(), vec![0, 2, 1, 3]);
    }

    #[test]
    fn up_and_down_move_the_selection_when_focused() {
        let (mut root, mut state) = root_at(900.0);
        // Not focused: keys do nothing.
        root.event(&mut state, &key(NamedKey::ArrowDown));
        assert!(state.is_empty());

        root.event(&mut state, &key(NamedKey::Tab));
        assert!(root.is_focus_active(), "the scaffold is a Tab stop");
        root.event(&mut state, &key(NamedKey::ArrowDown));
        assert_eq!(state, vec![0], "Down from nothing selects the first");
        refresh(&mut root, &mut state, 900.0);
        root.event(&mut state, &key(NamedKey::ArrowDown));
        refresh(&mut root, &mut state, 900.0);
        root.event(&mut state, &key(NamedKey::ArrowDown));
        refresh(&mut root, &mut state, 900.0);
        assert_eq!(state, vec![0, 1, 2]);
        // At the end Down stays put and fires nothing.
        root.event(&mut state, &key(NamedKey::ArrowDown));
        assert_eq!(state, vec![0, 1, 2]);
        root.event(&mut state, &key(NamedKey::ArrowUp));
        assert_eq!(state, vec![0, 1, 2, 1]);
        refresh(&mut root, &mut state, 900.0);
        root.event(&mut state, &key(NamedKey::Home));
        assert_eq!(state, vec![0, 1, 2, 1, 0]);
    }

    #[test]
    fn the_keyboard_reaches_a_section_in_single_pane_mode_and_escape_goes_back() {
        let (mut root, mut state) = root_at(400.0);
        root.event(&mut state, &key(NamedKey::Tab));
        root.event(&mut state, &key(NamedKey::ArrowDown));
        assert_eq!(state, vec![0], "list mode: Down opens the first section");
        refresh(&mut root, &mut state, 400.0);

        // Detail mode: the list is gone, so Up/Down do nothing.
        root.event(&mut state, &key(NamedKey::ArrowDown));
        assert_eq!(state, vec![0]);
        // Escape is the keyboard's way back.
        root.event(&mut state, &key(NamedKey::Escape));
        assert_eq!(state, vec![0, BACK]);
        refresh(&mut root, &mut state, 400.0);
        root.event(&mut state, &key(NamedKey::ArrowDown));
        assert_eq!(state, vec![0, BACK, 0], "the list is reachable again");
    }

    /// A leaf counting its builds and teardowns.
    struct Counted {
        builds: Rc<Cell<u32>>,
        teardowns: Rc<Cell<u32>>,
    }

    struct CountedWidget;

    impl View<Log> for Counted {
        type Element = CountedWidget;
        fn build(&self, _ctx: &mut BuildCtx<'_>) -> CountedWidget {
            self.builds.set(self.builds.get() + 1);
            CountedWidget
        }
        fn rebuild(&self, _p: &Self, _e: &mut CountedWidget, _c: &mut BuildCtx<'_>) -> ChangeFlags {
            ChangeFlags::NONE
        }
        fn teardown(&self, _e: &mut CountedWidget, _c: &mut BuildCtx<'_>) {
            self.teardowns.set(self.teardowns.get() + 1);
        }
    }

    impl Widget for CountedWidget {
        fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
            bc.constrain(Size::new(10.0, 10.0))
        }
        fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    }

    #[test]
    fn the_detail_survives_a_resize_across_the_breakpoint() {
        let builds = Rc::new(Cell::new(0));
        let teardowns = Rc::new(Cell::new(0));
        let make = || {
            glyph_two_pane(
                sections(),
                Counted {
                    builds: builds.clone(),
                    teardowns: teardowns.clone(),
                },
            )
            .selected(Some(1))
            .on_back(|s: &mut Log| s.push(BACK))
        };
        let view = make();
        let mut w = build(&view);
        wide(&mut w);
        assert_eq!(w.mode, Mode::Wide);
        let pod_size = w.detail.size();
        narrow(&mut w);
        assert_eq!(w.mode, Mode::Detail);
        assert_ne!(w.detail.size(), pod_size, "re-laid at the new width");
        wide(&mut w);
        assert_eq!(w.mode, Mode::Wide);
        // A rebuild in between diffs the same pod.
        let again = make();
        rebuild(&again, &view, &mut w);
        narrow(&mut w);
        assert_eq!((builds.get(), teardowns.get()), (1, 0), "never rebuilt");
    }

    #[test]
    fn empty_detail_shows_in_two_pane_mode_with_nothing_selected() {
        let view = pane(None).empty_detail(SizedBox::<Log>(None, None));
        let mut w = build(&view);
        wide(&mut w);
        let empty = w.empty_detail.as_ref().expect("a pod");
        assert_eq!(empty.origin().x, DEFAULT_LIST_WIDTH + DIVIDER_WIDTH);
        assert_eq!(empty.size().height, 600.0);
        assert_eq!(w.detail.size(), Size::ZERO, "the detail is not shown");
        // Narrow: the list wins, the empty state is not laid out.
        let mut n = build(&view);
        narrow(&mut n);
        assert_eq!(n.empty_detail.as_ref().unwrap().size(), Size::ZERO);
        // Selecting swaps it out for the detail.
        let mut s = build(&pane(Some(0)).empty_detail(SizedBox::<Log>(None, None)));
        wide(&mut s);
        assert!(s.detail.size().width > 0.0);
        assert_eq!(s.empty_detail.as_ref().unwrap().size(), Size::ZERO);
    }

    #[test]
    fn headers_sit_above_each_pane() {
        let view = pane(Some(0))
            .list_header(SizedBox::<Log>(None, Some(30.0)))
            .detail_header(SizedBox::<Log>(None, Some(20.0)));
        let mut w = build(&view);
        wide(&mut w);
        assert_eq!(w.list_header.as_ref().unwrap().size().height, 30.0);
        assert_eq!(w.list.origin().y, 30.0);
        assert_eq!(w.list.size().height, 570.0);
        assert_eq!(w.detail_header.as_ref().unwrap().size().height, 20.0);
        assert_eq!(w.detail.origin().y, 20.0);
        assert_eq!(w.detail.size().height, 580.0);
    }

    #[test]
    fn the_back_row_is_a_button_with_a_click_action_and_its_own_bounds() {
        let (mut root, mut state) = root_at(400.0);
        state.push(1);
        refresh(&mut root, &mut state, 400.0);
        let update = semantics_of(&root);
        let (id, back) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Back"))
            .expect("a back button");
        assert!(back.supports_action(Action::Click));
        let b = back.bounds().expect("bounds");
        assert_eq!((b.x0, b.y0), (0.0, 0.0));
        assert_eq!(b.y1 - b.y0, BACK_HEIGHT, "the hit rect, not the widget");
        assert!(b.x1 < 400.0);

        // Drive the click through the accessibility action path.
        let target = *id;
        let before = state.len();
        root.perform_accessibility_action(&mut state, target, Action::Click);
        assert_eq!(state.len(), before + 1);
        assert_eq!(state.last(), Some(&BACK));
    }

    #[test]
    fn semantics_is_a_list_of_rows_and_a_region_labelled_by_the_selection() {
        let (mut root, mut state) = root_at(900.0);
        state.push(1);
        refresh(&mut root, &mut state, 900.0);
        let update = semantics_of(&root);
        assert!(update.nodes.iter().any(|(_, n)| n.role() == Role::List));
        let (_, region) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Region)
            .expect("a detail region");
        assert_eq!(region.label(), Some("Network"));
        let selected: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.label() == Some("Network"))
            .filter(|(_, n)| n.role() != Role::Region)
            .map(|(_, n)| n.is_selected())
            .collect();
        assert_eq!(selected, vec![Some(true)], "the row carries its state");
        let general = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("General"))
            .expect("a general row");
        assert_eq!(general.1.is_selected(), Some(false));
        // Two-pane mode has no back affordance.
        assert!(update.nodes.iter().all(|(_, n)| n.label() != Some("Back")));

        // Narrow list mode: no detail region at all.
        let (root, _) = root_at(400.0);
        let update = semantics_of(&root);
        assert!(update.nodes.iter().all(|(_, n)| n.role() != Role::Region));
    }

    #[test]
    fn an_unchanged_rebuild_reports_nothing_layout_and_a_selection_change_relayouts() {
        let a = pane(Some(1));
        let mut w = build(&a);
        wide(&mut w);
        let flags = rebuild(&pane(Some(1)), &a, &mut w);
        assert!(!flags.contains(ChangeFlags::LAYOUT), "{flags:?}");
        let flags = rebuild(&pane(None), &a, &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.selected, None);
        let flags = rebuild(&pane(None).breakpoint(1000.0), &pane(None), &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT));
    }

    #[test]
    fn a_shrinking_section_set_drops_a_stale_selection_and_an_armed_back_press() {
        let before = pane(Some(2));
        let mut w = build(&before);
        narrow(&mut w);
        assert!(w.back_visible());
        let at = w.back_rect.center();
        dispatch(&mut w, &[ptr(PointerPhase::Down, at)]);
        assert!(w.back_captured);

        // Two sections only: index 2 is gone, and so is `on_back`.
        let after: GlyphTwoPaneView<Log> = glyph_two_pane(
            vec![pane_section("General"), pane_section("Network")],
            SizedBox::<Log>(None, None),
        )
        .selected(Some(2));
        let flags = rebuild(&after, &before, &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert_eq!(w.selected, None, "an out-of-range selection is none");
        assert!(!w.back_captured && !w.back_pressed);
        narrow(&mut w);
        assert_eq!(w.mode, Mode::List, "the list is reachable, not stranded");
    }

    #[test]
    fn a_hidden_pane_takes_no_pointer_input() {
        // Detail mode: a press where the list's first row would be reaches
        // nothing, because the list is hidden.
        let mut w = build(&pane(Some(1)));
        narrow(&mut w);
        let below_back = Point::new(100.0, BACK_HEIGHT + LIST_PAD_Y + 20.0);
        assert!(tap(&mut w, below_back).is_empty());
    }

    #[test]
    fn a_non_baseline_theme_changes_the_hairline_colour() {
        let sentinel = Color::from_rgb8(0x12, 0x34, 0x56);
        let mut theme = crate::baseline();
        theme.light.outline_variant = sentinel;
        theme.dark.outline_variant = sentinel;
        let mut w = build(&pane(Some(1)));
        let size = layout_in(&mut w, Size::new(900.0, 600.0), Some(&theme));
        let rec = paint(&mut w, size, Some(&theme));
        assert!(rec.strokes.iter().any(|s| s.3 == sentinel));
        let (_, _, base, _, _, _, _) = resolve_colors(None);
        assert!(rec.strokes.iter().all(|s| s.3 != base));

        // The back row's wash follows the theme's `on_surface`.
        let mut theme = crate::baseline();
        theme.light.on_surface = sentinel;
        theme.dark.on_surface = sentinel;
        let mut w = build(&pane(Some(1)));
        let size = layout_in(&mut w, Size::new(400.0, 600.0), Some(&theme));
        w.back_pressed = true;
        let rec = paint(&mut w, size, Some(&theme));
        let wash = with_alpha(sentinel, PRESS_WASH_ALPHA);
        assert!(rec.fills.iter().any(|f| f.2 == wash));
    }

    #[test]
    fn focus_routing_ignores_a_hidden_pane() {
        // Only the panes showing are offered keys; the widget is a Tab stop
        // only while there are sections.
        assert!(build(&pane(None)).is_focusable());
        let empty: GlyphTwoPaneView<Log> = glyph_two_pane(Vec::new(), SizedBox::<Log>(None, None));
        assert!(!build(&empty).is_focusable());
        let mut w = build(&pane(Some(1)));
        narrow(&mut w);
        assert_eq!(w.visible_pods().len(), 1, "only the detail takes part");
        wide(&mut w);
        assert_eq!(w.visible_pods().len(), 2);
    }

    /// A pane whose detail is one pressable control that logs `CONTROL`.
    const CONTROL: i32 = 100;

    fn pane_with_control(selected: Option<usize>) -> GlyphTwoPaneView<Log> {
        glyph_two_pane(
            sections(),
            glyph_list_row::<Log>("Control").on_press(|s: &mut Log| s.push(CONTROL)),
        )
        .selected(selected)
        .on_select(|s: &mut Log, i| s.push(i as i32))
        .on_back(|s: &mut Log| s.push(BACK))
    }

    /// The first list row's centre in wide mode, and a point inside the detail.
    fn row_point(i: usize) -> Point {
        Point::new(40.0, LIST_PAD_Y + 20.0 + i as f64 * 48.0)
    }

    fn detail_point() -> Point {
        Point::new(DEFAULT_LIST_WIDTH + DIVIDER_WIDTH + 40.0, 30.0)
    }

    #[test]
    fn a_list_hidden_mid_gesture_is_cancelled_and_starts_fresh() {
        let mut w = build(&pane_with_control(Some(1)));
        wide(&mut w);
        // Hold row 2 (not the selection), then the width drops: the list hides.
        dispatch(&mut w, &[ptr(PointerPhase::Down, row_point(2))]);
        assert!(w.list.is_active());
        narrow(&mut w);
        assert_eq!(w.mode, Mode::Detail);
        // The pane widens again before any event reaches the widget.
        wide(&mut w);
        // A fresh tap on the other pane reaches it; the stale row fires nothing.
        let log = tap(&mut w, detail_point());
        assert_eq!(log, vec![CONTROL]);
        assert!(!w.list.is_active() && !w.detail.is_active());
        // And the list works again from scratch.
        assert_eq!(tap(&mut w, row_point(0)), vec![0]);
    }

    #[test]
    fn a_detail_hidden_by_back_is_cancelled_and_starts_fresh() {
        let mut w = build(&pane_with_control(Some(1)));
        narrow(&mut w);
        assert_eq!(w.mode, Mode::Detail);
        // Hold the control in the detail, then Escape clears the selection.
        dispatch(
            &mut w,
            &[ptr(
                PointerPhase::Down,
                Point::new(40.0, BACK_HEIGHT + 30.0),
            )],
        );
        assert!(w.detail.is_active());
        // The app's back handler clears the selection (the key path ends in
        // `go_back`; drive it directly, the widget is not focused here).
        let mut ctx_state = Log::new();
        {
            let size = w.size;
            let sa: &mut dyn Any = &mut ctx_state;
            let mut ctx = EventCtx::new(sa, Point::ZERO, size);
            w.go_back(&mut ctx);
        }
        assert_eq!(ctx_state, vec![BACK]);
        rebuild(
            &pane_with_control(None),
            &pane_with_control(Some(1)),
            &mut w,
        );
        narrow(&mut w);
        assert_eq!(w.mode, Mode::List);
        // The detail comes back (a section is picked again) in wide mode.
        rebuild(
            &pane_with_control(Some(1)),
            &pane_with_control(None),
            &mut w,
        );
        wide(&mut w);
        let log = tap(&mut w, row_point(0));
        assert_eq!(log, vec![0], "the stale detail control took nothing");
        assert!(!w.detail.is_active());
        assert_eq!(tap(&mut w, detail_point()), vec![CONTROL]);
    }

    #[test]
    fn a_hidden_pane_is_cancelled_even_while_still_hidden_at_the_next_event() {
        let mut w = build(&pane_with_control(Some(1)));
        wide(&mut w);
        dispatch(&mut w, &[ptr(PointerPhase::Down, row_point(2))]);
        narrow(&mut w);
        dispatch(&mut w, &[ptr(PointerPhase::Move, Point::new(10.0, 10.0))]);
        assert!(!w.list.is_active(), "cleared at the next event");
    }

    #[test]
    fn a_held_back_press_dies_with_the_affordance() {
        let mut w = build(&pane(Some(2)));
        narrow(&mut w);
        let at = w.back_rect.center();
        dispatch(&mut w, &[ptr(PointerPhase::Down, at)]);
        assert!(w.back_captured);
        wide(&mut w);
        assert!(!w.back_captured && !w.back_pressed);
    }

    #[test]
    fn keys_before_a_rebuild_step_from_the_last_key() {
        let mut w = build(&pane(Some(0)));
        wide(&mut w);
        let state = {
            let mut log = Log::new();
            let size = w.size;
            let sa: &mut dyn Any = &mut log;
            let mut ctx = EventCtx::new(sa, Point::ZERO, size);
            for _ in 0..2 {
                let k = KeyEvent {
                    key: Key::Named(NamedKey::ArrowDown),
                    modifiers: Modifiers::default(),
                    repeat: false,
                };
                w.key(&mut ctx, &k);
            }
            log
        };
        assert_eq!(state, vec![1, 2], "no rebuild between: row+1 then row+2");
        // A rebuild confirms the selection and clears the cursor.
        rebuild(&pane(Some(2)), &pane(Some(0)), &mut w);
        assert_eq!(w.key_cursor, None);
    }

    /// Every fill the whole widget paints, in paint order; `None` radius is a
    /// plain rect.
    #[derive(Default)]
    struct Fills(Vec<(Point, Size, Option<f64>, Color)>);

    impl PaintScene for Fills {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.0.push((o, s, None, c));
        }
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, c: Color) {
            self.0.push((o, s, Some(radius), c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, _p0: Point, _p1: Point, _w: f64, _c: Color) {}
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
    }

    /// The row backgrounds of a wide layout: fills as wide as a row.
    fn row_fills(w: &mut GlyphTwoPaneWidget) -> Vec<(Point, Size, Option<f64>, Color)> {
        let size = wide(w);
        let mut rec = Fills::default();
        w.paint(&mut PaintCtx::new(Point::ZERO, size), &mut rec);
        let row_width = DEFAULT_LIST_WIDTH - LIST_PAD_X * 2.0;
        rec.0.retain(|f| f.1.width == row_width);
        rec.0
    }

    /// The unthemed row surface and raised colours.
    fn surface_and_raised() -> (Color, Color) {
        let (bg, _, _, raised, _, _, _) = resolve_colors(None);
        (bg, raised)
    }

    #[test]
    fn without_the_new_builders_layout_and_row_paint_are_unchanged() {
        let view = pane(Some(1)).list_header(SizedBox::<Log>(None, Some(30.0)));
        let mut w = build(&view);
        wide(&mut w);
        assert!(w.list_footer.is_none());
        assert_eq!(w.list.origin(), Point::new(0.0, 30.0));
        assert_eq!(w.list.size(), Size::new(DEFAULT_LIST_WIDTH, 570.0));

        // One square surface fill per row, nothing else behind any of them.
        let fills = row_fills(&mut w);
        let (surface, _) = surface_and_raised();
        assert_eq!(fills.len(), 3);
        assert!(fills.iter().all(|f| f.2.is_none() && f.3 == surface));
        assert_eq!(fills[0].0, Point::new(LIST_PAD_X, 30.0 + LIST_PAD_Y));
        assert_eq!(fills[1].0.y, fills[0].0.y + fills[0].1.height + ROW_GAP);
    }

    #[test]
    fn the_row_options_reach_every_built_row() {
        let (surface, raised) = surface_and_raised();

        let mut w = build(&pane(Some(1)).row_corner_radius(8.0));
        let fills = row_fills(&mut w);
        assert_eq!(fills.len(), 3);
        assert!(fills.iter().all(|f| f.2 == Some(8.0) && f.3 == surface));

        let mut w = build(&pane(Some(1)).row_fill(GlyphRowFill::None));
        assert!(row_fills(&mut w).is_empty());

        let mut w = build(
            &pane(Some(1))
                .row_fill(GlyphRowFill::None)
                .row_selected_style(GlyphRowSelected::Filled),
        );
        let fills = row_fills(&mut w);
        assert_eq!(fills.len(), 1, "only the selected row");
        assert_eq!(fills[0].3, raised);
    }

    #[test]
    fn rebuild_reacts_to_each_row_option() {
        let plain = || pane(Some(1));
        let mut w = build(&plain());
        let before = row_fills(&mut w);

        let next: [fn() -> GlyphTwoPaneView<Log>; 3] = [
            || pane(Some(1)).row_fill(GlyphRowFill::None),
            || pane(Some(1)).row_corner_radius(8.0),
            || pane(Some(1)).row_selected_style(GlyphRowSelected::Filled),
        ];
        for next in next {
            let flags = rebuild(&next(), &plain(), &mut w);
            assert!(flags.contains(ChangeFlags::PAINT), "{flags:?}");
            assert_ne!(row_fills(&mut w), before);
            rebuild(&plain(), &next(), &mut w);
            assert_eq!(row_fills(&mut w), before, "and back to the default");
        }
    }

    fn footed(selected: Option<usize>) -> GlyphTwoPaneView<Log> {
        pane(selected)
            .list_header(SizedBox::<Log>(None, Some(30.0)))
            .list_footer(glyph_list_row::<Log>("Foot").on_press(|s: &mut Log| s.push(CONTROL)))
    }

    #[test]
    fn a_footer_is_pinned_under_a_shortened_list() {
        for (selected, max, pane_width) in [
            (Some(1), Size::new(900.0, 600.0), DEFAULT_LIST_WIDTH),
            (None, Size::new(400.0, 600.0), 400.0),
        ] {
            let mut w = build(&footed(selected));
            layout_in(&mut w, max, None);
            let footer = w.list_footer.as_ref().expect("a pod");
            let (at, size) = (footer.origin(), footer.size());
            assert_eq!(size.width, pane_width);
            assert!(size.height > 0.0 && size.height < 100.0, "natural height");
            assert_eq!(at, Point::new(0.0, 600.0 - size.height));
            assert_eq!(w.list.size().height, 600.0 - 30.0 - size.height);
            assert_eq!(w.list.origin().y + w.list.size().height, at.y);
            // A tap reaches it.
            assert_eq!(tap(&mut w, Point::new(40.0, at.y + 10.0)), vec![CONTROL]);
        }
        // A hidden list takes its footer with it.
        let mut w = build(&footed(Some(1)));
        narrow(&mut w);
        assert_eq!(w.list_footer.as_ref().unwrap().size(), Size::ZERO);
        assert_eq!(w.visible_pods().len(), 1);
    }

    #[test]
    fn a_pane_shorter_than_header_and_footer_clamps_the_list_at_zero() {
        let view = pane(Some(0))
            .list_header(SizedBox::<Log>(None, Some(30.0)))
            .list_footer(SizedBox::<Log>(None, Some(40.0)));
        for height in [50.0, 20.0, 0.0] {
            let mut w = build(&view);
            let size = layout_in(&mut w, Size::new(900.0, height), None);
            assert_eq!(w.list.size().height, 0.0);
            let footer = w.list_footer.as_ref().unwrap();
            assert!(footer.origin().y + footer.size().height <= height);
            paint(&mut w, size, None);
        }
    }

    fn footed_logic(s: &mut Log) -> GlyphTwoPaneView<Log> {
        let selected = s.iter().rev().find(|&&i| (0..CONTROL).contains(&i));
        pane(selected.map(|&i| i as usize))
            .list_footer(frust::button("Foot", |s: &mut Log| s.push(CONTROL)))
    }

    #[test]
    fn the_footer_is_focused_after_the_list_and_published_outside_it() {
        let mut root: RenderRoot<Log, GlyphTwoPaneView<Log>> = RenderRoot::new();
        let mut state = vec![1];
        let mut logic = footed_logic;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(900.0, 600.0), &mut tcx as &mut dyn Any);
        root.paint(&mut DiscardScene, FrameTime::ZERO);

        // The scaffold (its list) first, then the footer.
        root.event(&mut state, &key(NamedKey::Tab));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(
            state,
            vec![1],
            "Enter on the list does not press the footer"
        );
        root.event(&mut state, &key(NamedKey::Tab));
        root.event(&mut state, &key(NamedKey::Enter));
        assert_eq!(state, vec![1, CONTROL]);

        let update = root.semantics();
        let (_, list) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::List)
            .expect("the list");
        let (foot, _) = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Foot"))
            .expect("the footer button");
        assert!(!list.children().contains(foot));
        let network = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Network") && n.role() != Role::Region)
            .expect("the selected row");
        assert_eq!(network.1.is_selected(), Some(true));
    }

    #[test]
    fn restyled_rows_still_report_the_selection() {
        fn logic(_: &mut Log) -> GlyphTwoPaneView<Log> {
            pane(Some(1))
                .row_fill(GlyphRowFill::None)
                .row_corner_radius(8.0)
                .row_selected_style(GlyphRowSelected::Tinted)
        }
        let mut root: RenderRoot<Log, GlyphTwoPaneView<Log>> = RenderRoot::new();
        let mut state = Log::new();
        let mut logic = logic;
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(900.0, 600.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let selected: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.label() == Some("Network") && n.role() != Role::Region)
            .map(|(_, n)| n.is_selected())
            .collect();
        assert_eq!(selected, vec![Some(true)]);
    }

    #[test]
    fn rebuild_adds_updates_and_removes_the_footer() {
        let builds = Rc::new(Cell::new(0));
        let teardowns = Rc::new(Cell::new(0));
        let counted = || {
            pane(None).list_footer(Counted {
                builds: builds.clone(),
                teardowns: teardowns.clone(),
            })
        };
        let bare = pane(None);
        let mut w = build(&bare);
        wide(&mut w);

        let flags = rebuild(&counted(), &bare, &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT));
        wide(&mut w);
        assert_eq!(w.list.size().height, 590.0);

        rebuild(&counted(), &counted(), &mut w);
        assert_eq!((builds.get(), teardowns.get()), (1, 0), "diffed in place");

        let flags = rebuild(&bare, &counted(), &mut w);
        assert!(flags.contains(ChangeFlags::LAYOUT));
        assert!(w.list_footer.is_none());
        assert_eq!(teardowns.get(), 1);
        wide(&mut w);
        assert_eq!(w.list.size().height, 600.0);

        // Teardown of the whole view reaches the footer.
        let view = counted();
        let mut w = build(&view);
        let mut counter = 0u64;
        View::<Log>::teardown(&view, &mut w, &mut BuildCtx::new(&mut counter));
        assert_eq!(teardowns.get(), 2);
    }
}
