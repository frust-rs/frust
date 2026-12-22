//! [`glyph_list`]/[`GlyphListView`] + [`GlyphListItem`]: a bordered, rounded
//! list whose rows are **data** (not child views) — a 32px glyph box, a
//! title/sub column, optional meta, selected mark and chevron (Glyph's
//! `.list`/`.list-item`). A row needing a leading/trailing *view* is
//! [`crate::list_row`], which shares this module's metrics and helpers.
//!
//! The widget shapes/paints its own text (like [`super::badge`]) and hit-tests
//! presses itself: `on_press(index)` fires on a release inside the pressed row,
//! and `Cancel` clears the wash — controlled, never self-mutating.
//! [`GlyphListItem::selected`] makes a row selectable: the mark's width is
//! reserved either way (a selection change never re-wraps the title), a
//! selected row paints a check left of the chevron, and its node carries the
//! selected state.
//!
//! Tokens: container `surface_container` + `outline` border, `shape.medium`
//! corner, `outline_variant` hairlines; glyph box `surface_container_high`;
//! glyph char and check `primary`; title `on_surface`; sub/meta/chevron
//! `on_surface_variant`; pressed wash `on_surface` at [`PRESS_WASH_ALPHA`].
//! Families come from the live type scale (glyph `headlineSmall`, title
//! `titleSmall`, sub/meta `bodySmall`), so a theme swap reshapes every row.
//! Unthemed, each falls back to the Glyph **dark** constant and font stack.

use crate::badge::LayoutGuard;
use std::rc::Rc;

use frust::authoring::text::{
    FontFamily, FontWeight, GenericSlot, TextContext, TextLayout, TextOverflow, TextStyle,
};
use frust::authoring::{Action, Role};
use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent, LayoutCtx, PaintCtx,
    PaintScene, PointerPhase, SemanticsCtx, View, Widget,
};
use frust::{ShapeScale, Theme};
use kurbo::{Point, Rect, RoundedRect, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::press::presses;

/// Corner-rounding tolerance for the container border stroke.
const PATH_TOLERANCE: f64 = 0.1;
/// Horizontal padding inside a row, in logical px.
pub(crate) const ROW_PAD_X: f64 = 14.0;
/// Vertical padding inside a row, in logical px.
pub(crate) const ROW_PAD_Y: f64 = 12.0;
/// The leading glyph box edge, in logical px.
pub(crate) const GLYPH_BOX: f64 = 32.0;
/// Gap between the glyph box and the text column, in logical px.
pub(crate) const GLYPH_GAP: f64 = 12.0;
/// Gap between the title and sub rows, in logical px.
pub(crate) const TITLE_SUB_GAP: f64 = 2.0;
/// Gap between the text column / meta and the chevron, in logical px.
pub(crate) const CHEVRON_GAP: f64 = 12.0;
/// The chevron's arm length, in logical px.
const CHEVRON_ARM: f64 = 4.5;
/// The chevron stroke width, in logical px.
const CHEVRON_WIDTH: f64 = 1.5;
/// The selected mark's box edge (the check is drawn inside it), in logical px.
const CHECK_BOX: f64 = 12.0;
/// Container border width, in logical px.
const LIST_BORDER_WIDTH: f64 = 1.0;
/// Row divider (hairline) width, in logical px.
pub(crate) const DIVIDER_WIDTH: f64 = 1.0;
/// The pressed-row wash alpha over `on_surface`.
pub(crate) const PRESS_WASH_ALPHA: f32 = 0.06;
/// The `primary` wash alpha behind a tinted selected row.
pub(crate) const SELECTED_TINT_ALPHA: f32 = 0.12;
/// The narrowest a text column is ever given, in logical px.
pub(crate) const TEXT_COL_MIN: f64 = 20.0;
/// The row width when the incoming constraint is unbounded, in logical px.
pub(crate) const INTRINSIC_WIDTH: f64 = 280.0;

/// Title font size, in logical px.
const TITLE_SIZE: f32 = 13.0;
/// Sub-title font size, in logical px.
const SUB_SIZE: f32 = 11.5;
/// Meta font size, in logical px.
const META_SIZE: f32 = 11.5;
/// The glyph-box glyph font size, in logical px.
const GLYPH_SIZE: f32 = 14.0;

/// Unthemed corner-radius fallback — Glyph `--radius-md` (10px).
const LIST_RADIUS_FALLBACK: f64 = 10.0;
/// Glyph-box corner radius fallback — `--radius-sm` (6px).
const GLYPH_BOX_RADIUS_FALLBACK: f64 = 6.0;

// ---- Unthemed fallback constants (Glyph **dark** values) ---------------

const LIST_BG: Color = Color::from_rgb8(0x16, 0x1a, 0x23); // bg-surface
const LIST_BORDER: Color = Color::from_rgb8(0x3e, 0x3f, 0x44); // outline
const LIST_DIVIDER: Color = Color::from_rgb8(0x2a, 0x2d, 0x33); // outline-variant
const GLYPH_BOX_BG: Color = Color::from_rgb8(0x1e, 0x23, 0x30); // bg-raised
const GLYPH_FG: Color = Color::from_rgb8(0xff, 0xb6, 0x27); // accent
const TITLE_FG: Color = Color::from_rgb8(0xf2, 0xea, 0xd9); // fg
const MUTED_FG: Color = Color::from_rgb8(0xa3, 0x9c, 0x88); // fg-muted
const PRESS_WASH_BASE: Color = Color::from_rgb8(0xf2, 0xea, 0xd9); // on_surface

/// Return `color` with its alpha channel replaced by `alpha`.
pub(crate) fn with_alpha(color: Color, alpha: f32) -> Color {
    let c = color.components;
    Color::new([c[0], c[1], c[2], alpha])
}

/// One row of a [`GlyphListView`]: a glyph char, a title, and optional sub /
/// meta text + a trailing chevron. Pure data — see the [module docs](self).
#[derive(Clone)]
pub struct GlyphListItem {
    glyph: String,
    title: String,
    sub: Option<String>,
    meta: Option<String>,
    chevron: bool,
    /// `None` until [`GlyphListItem::selected`] makes the row selectable.
    selected: Option<bool>,
}

/// Create a list row with a leading `glyph` char and a `title`.
pub fn glyph_list_item(glyph: impl Into<String>, title: impl Into<String>) -> GlyphListItem {
    GlyphListItem {
        glyph: glyph.into(),
        title: title.into(),
        sub: None,
        meta: None,
        chevron: false,
        selected: None,
    }
}

impl GlyphListItem {
    /// Add a sub-title line under the title.
    #[allow(clippy::should_implement_trait)] // `.sub(..)` is a builder, not arithmetic
    pub fn sub(mut self, sub: impl Into<String>) -> Self {
        self.sub = Some(sub.into());
        self
    }

    /// Add right-aligned meta text.
    pub fn meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    /// Show (or hide) the trailing chevron.
    pub fn chevron(mut self, chevron: bool) -> Self {
        self.chevron = chevron;
        self
    }

    /// Make the row selectable and set whether it is selected: a selected row
    /// paints the accent check mark before the chevron. Either value reserves
    /// the mark's width, so a selection change never re-wraps the title (see
    /// the [module docs](self)).
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = Some(on);
        self
    }
}

/// A view-held, typed row-press callback (erased on build).
type OnPress<State> = Rc<dyn Fn(&mut State, usize)>;

/// A declarative Glyph list. See the [module docs](self).
pub struct GlyphListView<State: 'static> {
    items: Vec<GlyphListItem>,
    on_press: Option<OnPress<State>>,
}

/// Create a Glyph list from `items`. Chain [`GlyphListView::on_press`] to make
/// rows interactive.
pub fn glyph_list<State: 'static>(items: Vec<GlyphListItem>) -> GlyphListView<State> {
    GlyphListView {
        items,
        on_press: None,
    }
}

impl<State: 'static> GlyphListView<State> {
    /// Fire `on_press(state, index)` on a release inside the row at `index`
    /// (fire-on-up-inside). The list never mutates itself; the app owns any
    /// resulting state change.
    pub fn on_press<F: Fn(&mut State, usize) + 'static>(mut self, on_press: F) -> Self {
        self.on_press = Some(Rc::new(on_press));
        self
    }
}

/// A minimal retained text run — see [`super::badge`]'s `GlyphLabel`.
pub(crate) struct GlyphLabel {
    content: String,
    /// One line, ellipsized at the wrap width, instead of wrapping.
    single_line: bool,
    layout: Option<TextLayout>,
    guard: LayoutGuard,
}

impl GlyphLabel {
    pub(crate) fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            single_line: false,
            layout: None,
            guard: LayoutGuard::default(),
        }
    }

    /// A label that keeps to one line and ends in `…` when it overflows.
    pub(crate) fn single_line(content: impl Into<String>) -> Self {
        Self {
            single_line: true,
            ..Self::new(content)
        }
    }

    pub(crate) fn layout(
        &mut self,
        ctx: &mut LayoutCtx,
        style: &TextStyle,
        max_width: Option<f32>,
    ) -> Size {
        if let Some(cached) = &self.layout
            && self.guard.matches(style, max_width)
        {
            return cached.size();
        }
        let stamp = LayoutGuard::stamp(style);
        let text_ctx = ctx.text_context::<TextContext>();
        let laid = if self.single_line {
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
        self.layout = Some(laid);
        self.guard.record(style, max_width, stamp);
        size
    }

    pub(crate) fn paint(&self, origin: Point, scene: &mut dyn PaintScene) {
        if let Some(layout) = &self.layout {
            for run in layout.to_scene_runs(origin) {
                scene.draw_glyph_run(run);
            }
        }
    }
}

/// A retained row: its text runs plus the laid-out `(y, height)` band used for
/// hit-testing and painting.
struct Row {
    glyph: GlyphLabel,
    glyph_size: Size,
    title: GlyphLabel,
    title_text: String,
    title_size: Size,
    sub: Option<GlyphLabel>,
    sub_size: Size,
    meta: Option<GlyphLabel>,
    meta_size: Size,
    chevron: bool,
    selected: Option<bool>,
    /// The text column's wrap width from the last layout.
    text_max: f64,
    y: f64,
    height: f64,
}

impl Row {
    fn from_item(item: &GlyphListItem) -> Self {
        Row {
            glyph: GlyphLabel::new(item.glyph.clone()),
            glyph_size: Size::ZERO,
            title: GlyphLabel::new(item.title.clone()),
            title_text: item.title.clone(),
            title_size: Size::ZERO,
            sub: item.sub.as_ref().map(GlyphLabel::new),
            sub_size: Size::ZERO,
            meta: item.meta.as_ref().map(GlyphLabel::new),
            meta_size: Size::ZERO,
            chevron: item.chevron,
            selected: item.selected,
            text_max: 0.0,
            y: 0.0,
            height: 0.0,
        }
    }
}

/// The retained widget for a [`GlyphListView`].
pub struct GlyphListWidget {
    rows: Vec<Row>,
    on_press: Option<frust::authoring::ErasedArgCallback<usize>>,
    /// The row currently pressed (armed by a `Down`), if any.
    pressed_row: Option<usize>,
    /// The row that captured the active gesture, if any.
    captured_row: Option<usize>,
}

impl<State: 'static> View<State> for GlyphListView<State> {
    type Element = GlyphListWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> GlyphListWidget {
        GlyphListWidget {
            rows: self.items.iter().map(Row::from_item).collect(),
            on_press: self
                .on_press
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            pressed_row: None,
            captured_row: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphListWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        // Rows are reconciled positionally (v1: no keyed-reconciliation
        // support here); any structural or content change rebuilds the row
        // set wholesale and drops a mid-gesture capture.
        let changed = prev.items.len() != self.items.len()
            || prev
                .items
                .iter()
                .zip(&self.items)
                .any(|(a, b)| !items_equal(a, b));
        if changed {
            element.rows = self.items.iter().map(Row::from_item).collect();
            element.pressed_row = None;
            element.captured_row = None;
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        // Always refresh the callback (a cheap closure swap, never a structural
        // change) so the newest app state is captured.
        element.on_press = self
            .on_press
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        flags
    }
}

fn items_equal(a: &GlyphListItem, b: &GlyphListItem) -> bool {
    a.glyph == b.glyph
        && a.title == b.title
        && a.sub == b.sub
        && a.meta == b.meta
        && a.chevron == b.chevron
        && a.selected == b.selected
}

/// Glyph's UI face stack (IBM Plex Mono): the title's, sub's and meta's
/// unthemed family.
fn ui_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// Glyph's display face stack (Space Mono): the glyph char's unthemed family.
fn display_face() -> FontFamily {
    FontFamily::stack_with_generic(["Space Mono"], GenericSlot::Monospace)
}

/// The title's style; family from the theme's `titleSmall` role.
pub(crate) fn title_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(TITLE_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.title_small.family.clone()))
        .with_weight(FontWeight::MEDIUM)
}

/// The sub line's style; family from the theme's `bodySmall` role.
pub(crate) fn sub_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(SUB_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.body_small.family.clone()))
        .with_weight(FontWeight::REGULAR)
}

/// The meta's style; family from the theme's `bodySmall` role.
pub(crate) fn meta_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(META_SIZE, color)
        .with_family(theme.map_or_else(ui_face, |t| t.type_scale.body_small.family.clone()))
        .with_weight(FontWeight::REGULAR)
}

/// The glyph char's style; family from the theme's `headlineSmall` role.
fn glyph_style(theme: Option<&Theme>, color: Color) -> TextStyle {
    TextStyle::new(GLYPH_SIZE, color)
        .with_family(
            theme.map_or_else(display_face, |t| t.type_scale.headline_small.family.clone()),
        )
        .with_weight(FontWeight::BOLD)
}

/// Resolve `(bg, border, divider, box_bg, glyph, title, muted)`.
#[allow(clippy::type_complexity)]
pub(crate) fn resolve_colors(
    theme: Option<&Theme>,
) -> (Color, Color, Color, Color, Color, Color, Color) {
    match theme {
        Some(theme) => {
            let s = theme.scheme();
            (
                s.surface_container,
                s.outline,
                s.outline_variant,
                s.surface_container_high,
                s.primary,
                s.on_surface,
                s.on_surface_variant,
            )
        }
        None => (
            LIST_BG,
            LIST_BORDER,
            LIST_DIVIDER,
            GLYPH_BOX_BG,
            GLYPH_FG,
            TITLE_FG,
            MUTED_FG,
        ),
    }
}

fn resolve_radius(theme: Option<&Theme>, size: Size) -> f64 {
    match theme {
        Some(theme) => ShapeScale::resolve(theme.shape.medium, size.width, size.height),
        None => LIST_RADIUS_FALLBACK,
    }
}

fn resolve_box_radius(theme: Option<&Theme>) -> f64 {
    match theme {
        Some(theme) => ShapeScale::resolve(theme.shape.small, GLYPH_BOX, GLYPH_BOX),
        None => GLYPH_BOX_RADIUS_FALLBACK,
    }
}

/// The pressed-row wash's base colour (`on_surface`), before
/// [`PRESS_WASH_ALPHA`].
pub(crate) fn resolve_press_base(theme: Option<&Theme>) -> Color {
    theme
        .map(|t| t.scheme().on_surface)
        .unwrap_or(PRESS_WASH_BASE)
}

/// The width a row's trailing marks take from the text column: the chevron
/// and the selected mark, each with its gap, the way meta reserves its own.
/// A selectable row reserves the mark whether or not it is selected.
pub(crate) fn marks_width(chevron: bool, selected: Option<bool>) -> f64 {
    let chevron_w = if chevron {
        CHEVRON_ARM + CHEVRON_GAP
    } else {
        0.0
    };
    let check_w = if selected.is_some() {
        CHECK_BOX + CHEVRON_GAP
    } else {
        0.0
    };
    chevron_w + check_w
}

/// Paint a row's trailing marks right to left from local `right_x` — the
/// chevron at the edge, then the selected mark (only when selected) — and
/// return the x left of both, which is where the next trailing item ends.
/// `row_y`/`row_h` are the row's local band; `o` is the paint origin.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_marks(
    scene: &mut dyn PaintScene,
    o: Point,
    row_y: f64,
    row_h: f64,
    right_x: f64,
    chevron: bool,
    selected: Option<bool>,
    muted: Color,
    accent: Color,
) -> f64 {
    let cy = o.y + row_y + row_h / 2.0;
    let mut right_x = right_x;
    if chevron {
        draw_chevron(scene, Point::new(o.x + right_x - CHEVRON_ARM, cy), muted);
        right_x -= CHEVRON_ARM + CHEVRON_GAP;
    }
    if let Some(on) = selected {
        if on {
            draw_check(
                scene,
                Point::new(o.x + right_x - CHECK_BOX / 2.0, cy),
                accent,
            );
        }
        right_x -= CHECK_BOX + CHEVRON_GAP;
    }
    right_x
}

impl GlyphListWidget {
    /// The row index containing local `y`, if any.
    fn row_at(&self, y: f64) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| y >= r.y && y < r.y + r.height)
    }
}

impl Widget for GlyphListWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Resolve every style up front so the immutable theme borrow ends
        // before the `&mut ctx` shaping calls below.
        let theme = Theme::from_layout_ctx(ctx);
        let (_, _, _, _, glyph_c, title_c, muted_c) = resolve_colors(theme);
        let glyph_style = glyph_style(theme, glyph_c);
        let title_style = title_style(theme, title_c);
        let sub_style = sub_style(theme, muted_c);
        let meta_style = meta_style(theme, muted_c);

        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            INTRINSIC_WIDTH
        };
        let text_col_x = ROW_PAD_X + GLYPH_BOX + GLYPH_GAP;

        let mut y = 0.0f64;
        for row in self.rows.iter_mut() {
            row.glyph_size = row.glyph.layout(ctx, &glyph_style, None);
            let meta_w = if let Some(meta) = row.meta.as_mut() {
                row.meta_size = meta.layout(ctx, &meta_style, None);
                row.meta_size.width + CHEVRON_GAP
            } else {
                0.0
            };
            let marks_w = marks_width(row.chevron, row.selected);
            row.text_max = (width - text_col_x - ROW_PAD_X - meta_w - marks_w).max(TEXT_COL_MIN);
            let text_col_max = row.text_max as f32;
            row.title_size = row.title.layout(ctx, &title_style, Some(text_col_max));
            let text_col_h = if let Some(sub) = row.sub.as_mut() {
                row.sub_size = sub.layout(ctx, &sub_style, Some(text_col_max));
                row.title_size.height + TITLE_SUB_GAP + row.sub_size.height
            } else {
                row.sub_size = Size::ZERO;
                row.title_size.height
            };
            let content_h = text_col_h.max(GLYPH_BOX);
            let height = content_h + ROW_PAD_Y * 2.0;
            row.y = y;
            row.height = height;
            y += height;
        }

        bc.constrain(Size::new(width, y))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (bg, border, divider, box_bg, accent, _title_c, muted_c) = resolve_colors(theme);
        let press_base = resolve_press_base(theme);
        let radius = resolve_radius(theme, ctx.size());
        let box_radius = resolve_box_radius(theme);
        let o = ctx.origin();
        let size = ctx.size();

        scene.fill_rounded_rect(o, size, radius, bg);

        let text_col_x = ROW_PAD_X + GLYPH_BOX + GLYPH_GAP;
        for (i, row) in self.rows.iter().enumerate() {
            let row_origin = o + Vec2::new(0.0, row.y);

            // Pressed wash.
            if self.pressed_row == Some(i) {
                scene.fill_rect(
                    row_origin,
                    Size::new(size.width, row.height),
                    with_alpha(press_base, PRESS_WASH_ALPHA),
                );
            }

            // Divider above every row but the first.
            if i > 0 {
                scene.stroke_line(
                    Point::new(o.x, row_origin.y),
                    Point::new(o.x + size.width, row_origin.y),
                    DIVIDER_WIDTH,
                    divider,
                );
            }

            // Glyph box + centered glyph char.
            let box_y = row.y + (row.height - GLYPH_BOX) / 2.0;
            scene.fill_rounded_rect(
                o + Vec2::new(ROW_PAD_X, box_y),
                Size::new(GLYPH_BOX, GLYPH_BOX),
                box_radius,
                box_bg,
            );
            let gx = ROW_PAD_X + (GLYPH_BOX - row.glyph_size.width) / 2.0;
            let gy = box_y + (GLYPH_BOX - row.glyph_size.height) / 2.0;
            row.glyph.paint(o + Vec2::new(gx, gy), scene);

            // Text column (title over optional sub), vertically centered.
            let text_col_h = if row.sub.is_some() {
                row.title_size.height + TITLE_SUB_GAP + row.sub_size.height
            } else {
                row.title_size.height
            };
            let text_top = row.y + (row.height - text_col_h) / 2.0;
            row.title.paint(o + Vec2::new(text_col_x, text_top), scene);
            if let Some(sub) = &row.sub {
                sub.paint(
                    o + Vec2::new(text_col_x, text_top + row.title_size.height + TITLE_SUB_GAP),
                    scene,
                );
            }

            // Chevron (far right), the selected mark, then meta to their left.
            let right_x = paint_marks(
                scene,
                o,
                row.y,
                row.height,
                size.width - ROW_PAD_X,
                row.chevron,
                row.selected,
                muted_c,
                accent,
            );
            if let Some(meta) = &row.meta {
                let mx = right_x - row.meta_size.width;
                let my = row.y + (row.height - row.meta_size.height) / 2.0;
                meta.paint(o + Vec2::new(mx, my), scene);
            }
        }

        // Container border on top of the row content.
        let rr = RoundedRect::from_rect(Rect::from_origin_size(Point::ORIGIN, size), radius);
        let path = rr.to_path(PATH_TOLERANCE);
        scene.stroke_path(o, &path, LIST_BORDER_WIDTH, &Brush::Solid(border));
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Pointer(p) = event else {
            return EventResult::Ignored;
        };
        if self.on_press.is_none() {
            return EventResult::Ignored;
        }
        match p.phase {
            PointerPhase::Down => {
                if !presses(p) {
                    return EventResult::Ignored;
                }
                if let Some(idx) = self.row_at(p.position.y) {
                    self.pressed_row = Some(idx);
                    self.captured_row = Some(idx);
                    ctx.capture_pointer();
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                EventResult::Ignored
            }
            PointerPhase::Move => {
                let Some(captured) = self.captured_row else {
                    return EventResult::Ignored;
                };
                // The wash follows the pointer in/out of the captured row.
                let inside_row = self.row_at(p.position.y) == Some(captured);
                let new_pressed = if inside_row { Some(captured) } else { None };
                if new_pressed != self.pressed_row {
                    self.pressed_row = new_pressed;
                    ctx.request_redraw();
                }
                EventResult::Handled
            }
            PointerPhase::Up => {
                let Some(captured) = self.captured_row.take() else {
                    return EventResult::Ignored;
                };
                let fired = self.row_at(p.position.y) == Some(captured);
                self.pressed_row = None;
                if fired && let Some(cb) = self.on_press.as_mut() {
                    cb(ctx, captured);
                }
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Cancel => {
                if self.captured_row.take().is_some() {
                    self.pressed_row = None;
                    ctx.request_redraw();
                    return EventResult::Handled;
                }
                EventResult::Ignored
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_container(
            Role::List,
            |_| {},
            |ctx| {
                for row in &self.rows {
                    ctx.push_node(Role::ListItem, |node| {
                        node.set_label(row.title_text.as_str());
                        node.add_action(Action::Click);
                        if let Some(on) = row.selected {
                            node.set_selected(on);
                        }
                    });
                }
            },
        );
    }
}

/// Draw a right-pointing chevron (`>`) centered at `center` in `color`.
fn draw_chevron(scene: &mut dyn PaintScene, center: Point, color: Color) {
    let top = Point::new(center.x - CHEVRON_ARM, center.y - CHEVRON_ARM);
    let tip = Point::new(center.x + CHEVRON_ARM, center.y);
    let bottom = Point::new(center.x - CHEVRON_ARM, center.y + CHEVRON_ARM);
    scene.stroke_line(top, tip, CHEVRON_WIDTH, color);
    scene.stroke_line(tip, bottom, CHEVRON_WIDTH, color);
}

/// Draw the selected mark — a check (`✓`) filling a [`CHECK_BOX`] square —
/// centered at `center` in `color`. Stroked like the chevron rather than
/// shaped, so it never depends on a face covering the glyph.
fn draw_check(scene: &mut dyn PaintScene, center: Point, color: Color) {
    let half = CHECK_BOX / 2.0;
    let start = Point::new(center.x - half, center.y);
    let knee = Point::new(center.x - half / 3.0, center.y + half * 2.0 / 3.0);
    let end = Point::new(center.x + half, center.y - half * 2.0 / 3.0);
    scene.stroke_line(start, knee, CHEVRON_WIDTH, color);
    scene.stroke_line(knee, end, CHEVRON_WIDTH, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::any::Any;

    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        rrects: Vec<(Point, Size, f64, Color)>,
        lines: usize,
        /// Every stroked line as `(p0, p1, color)`.
        strokes: Vec<(Point, Point, Color)>,
        glyph_colors: Vec<Color>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn fill_rounded_rect(&mut self, o: Point, s: Size, radius: f64, color: Color) {
            self.rrects.push((o, s, radius, color));
        }
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.lines += 1;
            self.strokes.push((p0, p1, c));
        }
        fn stroke_path(&mut self, _o: Point, _p: &kurbo::BezPath, _w: f64, _b: &Brush) {}
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.glyph_colors.push(c);
            }
        }
    }

    fn sample_items() -> Vec<GlyphListItem> {
        vec![
            glyph_list_item("$", "deploy")
                .sub("staged")
                .meta("2m")
                .chevron(true),
            glyph_list_item("#", "rollback").sub("ready").chevron(true),
        ]
    }

    fn build<S: 'static>(view: &GlyphListView<S>) -> GlyphListWidget {
        let mut counter = 0u64;
        View::<S>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout<S: 'static>(w: &mut GlyphListWidget, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        let _ = std::marker::PhantomData::<S>;
        w.layout(
            &mut lctx,
            &BoxConstraints::tight(Size::new(320.0, f64::INFINITY)),
        )
    }

    fn paint(w: &mut GlyphListWidget, size: Size, theme: Option<&Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    #[test]
    fn unthemed_container_and_glyph_use_fallback_constants() {
        let view: GlyphListView<()> = glyph_list(sample_items());
        let mut w = build(&view);
        let size = layout::<()>(&mut w, None);
        let rec = paint(&mut w, size, None);
        // First rounded rect is the container fill.
        assert_eq!(rec.rrects[0].3, LIST_BG);
        // A glyph-box fill (raised bg) appears among the rounded rects.
        assert!(rec.rrects.iter().any(|(_, _, _, c)| *c == GLYPH_BOX_BG));
        // Accent glyph chars are drawn.
        assert!(rec.glyph_colors.contains(&GLYPH_FG));
    }

    #[test]
    fn glyph_dark_and_light_container_differ() {
        let dark = crate::baseline();
        let light = dark.clone().with_brightness(frust::Brightness::Light);
        let view: GlyphListView<()> = glyph_list(sample_items());
        let mut wd = build(&view);
        let sd = layout::<()>(&mut wd, Some(&dark));
        let rec_d = paint(&mut wd, sd, Some(&dark));
        let mut wl = build(&view);
        let sl = layout::<()>(&mut wl, Some(&light));
        let rec_l = paint(&mut wl, sl, Some(&light));
        assert_eq!(rec_d.rrects[0].3, dark.scheme().surface_container);
        assert_eq!(rec_l.rrects[0].3, light.scheme().surface_container);
        assert_ne!(rec_d.rrects[0].3, rec_l.rrects[0].3);
    }

    fn ev(phase: PointerPhase, y: f64) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: Point::new(20.0, y),
            button: frust_core::PointerButton::Primary,
        })
    }

    // The concrete state type must stay `Vec<usize>` for the erased callback's
    // `Any` downcast — a slice would not round-trip.
    #[allow(clippy::ptr_arg)]
    fn dispatch(w: &mut GlyphListWidget, state: &mut Vec<usize>, e: &InputEvent) -> EventResult {
        let sa: &mut dyn Any = state;
        let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(320.0, 500.0));
        w.event(&mut ctx, e)
    }

    #[test]
    fn press_fires_on_up_inside_with_correct_index() {
        let view: GlyphListView<Vec<usize>> =
            glyph_list(sample_items()).on_press(|s: &mut Vec<usize>, i| s.push(i));
        let mut w = build(&view);
        layout::<Vec<usize>>(&mut w, None);
        let row1_mid = w.rows[1].y + w.rows[1].height / 2.0;

        let mut fired = Vec::new();
        dispatch(&mut w, &mut fired, &ev(PointerPhase::Down, row1_mid));
        assert_eq!(w.pressed_row, Some(1));
        dispatch(&mut w, &mut fired, &ev(PointerPhase::Up, row1_mid));
        assert_eq!(fired, vec![1]);
        assert_eq!(w.pressed_row, None);
        assert_eq!(w.captured_row, None);
    }

    #[test]
    fn up_outside_the_pressed_row_does_not_fire() {
        let view: GlyphListView<Vec<usize>> =
            glyph_list(sample_items()).on_press(|s: &mut Vec<usize>, i| s.push(i));
        let mut w = build(&view);
        layout::<Vec<usize>>(&mut w, None);
        let row0_mid = w.rows[0].y + w.rows[0].height / 2.0;
        let row1_mid = w.rows[1].y + w.rows[1].height / 2.0;

        let mut fired = Vec::new();
        dispatch(&mut w, &mut fired, &ev(PointerPhase::Down, row0_mid));
        dispatch(&mut w, &mut fired, &ev(PointerPhase::Move, row1_mid));
        assert_eq!(w.pressed_row, None, "wash clears when leaving the row");
        dispatch(&mut w, &mut fired, &ev(PointerPhase::Up, row1_mid));
        assert!(fired.is_empty());
    }

    #[test]
    fn cancel_clears_pressed_and_captured() {
        let view: GlyphListView<Vec<usize>> =
            glyph_list(sample_items()).on_press(|s: &mut Vec<usize>, i| s.push(i));
        let mut w = build(&view);
        layout::<Vec<usize>>(&mut w, None);
        let row0_mid = w.rows[0].y + w.rows[0].height / 2.0;

        let mut fired = Vec::new();
        dispatch(&mut w, &mut fired, &ev(PointerPhase::Down, row0_mid));
        assert_eq!(w.captured_row, Some(0));
        dispatch(&mut w, &mut fired, &ev(PointerPhase::Cancel, row0_mid));
        assert_eq!(w.pressed_row, None);
        assert_eq!(w.captured_row, None);
        dispatch(&mut w, &mut fired, &ev(PointerPhase::Up, row0_mid));
        assert!(fired.is_empty());
    }

    #[test]
    fn non_interactive_list_ignores_presses() {
        let view: GlyphListView<Vec<usize>> = glyph_list(sample_items());
        let mut w = build(&view);
        layout::<Vec<usize>>(&mut w, None);
        let mut fired = Vec::new();
        let y = w.rows[0].y + 4.0;
        let r = dispatch(&mut w, &mut fired, &ev(PointerPhase::Down, y));
        assert_eq!(r, EventResult::Ignored);
        assert_eq!(w.pressed_row, None);
    }

    #[test]
    fn semantics_is_a_list_with_a_node_per_row() {
        fn logic(_s: &mut ()) -> GlyphListView<()> {
            glyph_list(vec![
                glyph_list_item("$", "deploy"),
                glyph_list_item("#", "rollback"),
            ])
        }
        let mut root: frust_core::RenderRoot<(), GlyphListView<()>> = frust_core::RenderRoot::new();
        let mut state = ();
        root.rebuild(&mut logic, &mut state);
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(320.0, 400.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let (_, list) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::List)
            .expect("list contributes a Role::List node");
        assert_eq!(list.children().len(), 2);
        let labels: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::ListItem)
            .filter_map(|(_, n)| n.label())
            .collect();
        assert!(labels.contains(&"deploy"));
        assert!(labels.contains(&"rollback"));
    }

    // ---- Selected mark ----------------------------------------------------

    /// Three otherwise-identical rows: plain, selected, selectable but not
    /// selected.
    fn selectable_items() -> Vec<GlyphListItem> {
        let row = || glyph_list_item("$", "deploy").meta("2m").chevron(true);
        vec![row(), row().selected(true), row().selected(false)]
    }

    /// The strokes painted in `color` inside row `i`'s band.
    fn strokes_in_row(
        rec: &Recorder,
        w: &GlyphListWidget,
        i: usize,
        color: Color,
    ) -> Vec<(Point, Point)> {
        let (top, bottom) = (w.rows[i].y, w.rows[i].y + w.rows[i].height);
        rec.strokes
            .iter()
            .filter(|(p0, p1, c)| {
                *c == color && p0.y > top && p0.y < bottom && p1.y > top && p1.y < bottom
            })
            .map(|(p0, p1, _)| (*p0, *p1))
            .collect()
    }

    #[test]
    fn selected_item_reserves_the_mark_width_and_paints_the_check() {
        let view: GlyphListView<()> = glyph_list(selectable_items());
        let mut w = build(&view);
        let size = layout::<()>(&mut w, None);

        // The mark's width comes out of the text column, for either value.
        let reserved = w.rows[0].text_max - w.rows[1].text_max;
        assert!((reserved - (CHECK_BOX + CHEVRON_GAP)).abs() < 1e-9);
        assert_eq!(w.rows[1].text_max, w.rows[2].text_max);

        let rec = paint(&mut w, size, None);
        // Only the selected row paints the accent check (two strokes).
        assert!(strokes_in_row(&rec, &w, 0, GLYPH_FG).is_empty());
        assert!(strokes_in_row(&rec, &w, 2, GLYPH_FG).is_empty());
        let check = strokes_in_row(&rec, &w, 1, GLYPH_FG);
        assert_eq!(check.len(), 2);

        // It sits left of the chevron and right of the meta column.
        let check_min = check
            .iter()
            .map(|(a, b)| a.x.min(b.x))
            .fold(f64::MAX, f64::min);
        let check_max = check
            .iter()
            .map(|(a, b)| a.x.max(b.x))
            .fold(f64::MIN, f64::max);
        let chevron = strokes_in_row(&rec, &w, 1, MUTED_FG);
        let chevron_min = chevron
            .iter()
            .map(|(a, b)| a.x.min(b.x))
            .fold(f64::MAX, f64::min);
        assert!(check_max < chevron_min, "check is left of the chevron");
        let meta_right = size.width - ROW_PAD_X - marks_width(true, Some(true));
        assert!(check_min >= meta_right + CHEVRON_GAP - 1e-9);
    }

    #[test]
    fn list_without_selected_measures_as_before_the_mark_existed() {
        let mut w = build(&glyph_list::<()>(vec![
            glyph_list_item("$", "plain").chevron(true),
            glyph_list_item("#", "bare"),
        ]));
        layout::<()>(&mut w, None);
        // Width 320, text column starts at ROW_PAD_X + GLYPH_BOX + GLYPH_GAP
        // = 14 + 32 + 12 = 58 and leaves ROW_PAD_X = 14 on the right.
        // Chevron row also gives up CHEVRON_ARM + CHEVRON_GAP = 4.5 + 12:
        // 320 - 58 - 14 - 16.5 = 231.5. Chevron-less row: 320 - 58 - 14 = 248.
        assert_eq!(w.rows[0].text_max, 231.5);
        assert_eq!(w.rows[1].text_max, 248.0);
    }

    #[test]
    fn items_that_never_call_selected_reserve_no_mark_width() {
        assert_eq!(marks_width(false, None), 0.0);
        // Chevron only: 4.5 + 12 = 16.5, no CHECK_BOX (12) + gap (12) added.
        assert_eq!(marks_width(true, None), 16.5);
        // The mark adds exactly 12 + 12 = 24 once an item is selectable.
        assert_eq!(marks_width(true, Some(false)), 40.5);

        let mut w = build(&glyph_list::<()>(vec![
            glyph_list_item("$", "a").meta("2m").chevron(true),
            glyph_list_item("$", "a")
                .meta("2m")
                .chevron(true)
                .selected(false),
        ]));
        layout::<()>(&mut w, None);
        // Only the selectable row loses 24 px; the other keeps the full column.
        assert_eq!(w.rows[0].text_max - w.rows[1].text_max, 24.0);
    }

    #[test]
    fn selected_mark_follows_a_non_baseline_accent() {
        let sentinel = Color::from_rgb8(0x12, 0x34, 0x56);
        let mut theme = crate::baseline();
        theme.light.primary = sentinel;
        theme.dark.primary = sentinel;
        let view: GlyphListView<()> = glyph_list(selectable_items());
        let mut w = build(&view);
        let size = layout::<()>(&mut w, Some(&theme));
        let rec = paint(&mut w, size, Some(&theme));
        assert_eq!(strokes_in_row(&rec, &w, 1, sentinel).len(), 2);
        assert!(
            strokes_in_row(&rec, &w, 1, GLYPH_FG).is_empty(),
            "no baseline accent literal under a themed paint"
        );
    }

    #[test]
    fn semantics_carry_the_selected_state_only_for_selectable_rows() {
        fn logic(_s: &mut ()) -> GlyphListView<()> {
            glyph_list(vec![
                glyph_list_item("$", "plain"),
                glyph_list_item("$", "on").selected(true),
                glyph_list_item("$", "off").selected(false),
            ])
        }
        let mut root: frust_core::RenderRoot<(), GlyphListView<()>> = frust_core::RenderRoot::new();
        root.rebuild(&mut logic, &mut ());
        let mut tcx = TextContext::new();
        root.layout_with_text(Size::new(320.0, 400.0), &mut tcx as &mut dyn Any);
        let update = root.semantics();
        let selected_of = |label: &str| {
            update
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .map(|(_, n)| n.is_selected())
                .expect("row node")
        };
        assert_eq!(selected_of("plain"), None);
        assert_eq!(selected_of("on"), Some(true));
        assert_eq!(selected_of("off"), Some(false));
    }

    // ---- Typeface: every run's family follows its type-scale role ---------

    /// One row carrying every text run: glyph char, title, sub, meta.
    #[cfg(feature = "bundled-fonts")]
    fn full_row(_: &mut ()) -> GlyphListView<()> {
        glyph_list(vec![
            glyph_list_item("$", "deploy").sub("staging").meta("2m"),
        ])
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_paint_in_their_role_faces_under_the_glyph_theme() {
        use crate::badge::typeface_probe::{Face, painted_faces};
        let faces = painted_faces(full_row, crate::baseline(), Size::new(320.0, 400.0));
        // Glyph char, title, sub, meta.
        assert_eq!(
            faces,
            [
                Face::SpaceMono,
                Face::PlexMono,
                Face::PlexMono,
                Face::PlexMono
            ]
        );
    }

    #[cfg(feature = "bundled-fonts")]
    #[test]
    fn runs_follow_a_live_theme_family_swap() {
        use crate::badge::typeface_probe::{Face, faces_across_a_live_swap};
        let (before, after) = faces_across_a_live_swap(full_row, Size::new(320.0, 400.0));
        assert_eq!(
            before,
            [
                Face::SpaceMono,
                Face::PlexMono,
                Face::PlexMono,
                Face::PlexMono
            ]
        );
        assert_eq!(
            after,
            [
                Face::PlexMono,
                Face::SpaceMono,
                Face::SpaceMono,
                Face::SpaceMono
            ]
        );
    }
}
