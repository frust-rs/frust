//! [`glyph_table`]/[`GlyphTableView`]: a data table (a process table, a token
//! list) — a fixed header over a virtualized body, controlled sort and selection.
//!
//! The header is painted by this widget above a [`frust::ListView`], so it
//! never scrolls; the body builds only the window of rows on screen (the cell
//! builder runs for those rows alone). Column widths are resolved once per
//! layout — fixed columns first, then minimums, then flex shares of the rest,
//! with minimum and flex columns shrunk proportionally when they do not fit —
//! into a slot the table owns and every row reads, so header and body align.
//! Cell text keeps to one ellipsized line.
//!
//! Interaction is controlled: a press on a sortable header asks
//! [`GlyphTableView::on_sort`] for the next sort (none, ascending, descending,
//! ascending, …) and the app sorts its data; a press on a row, or Up/Down/
//! Home/End while the table holds focus, asks [`GlyphTableView::on_select`].
//! Keys keep the selected row in view through the body's scroll controller.
//!
//! The table is square and unframed by default. [`GlyphTableView::corner_radius`]
//! rounds it: ground, header and body paint inside one rounded clip.
//! [`GlyphTableView::border`] strokes a 1 px outline on the same shape. Both are
//! paint only: layout and hit targets stay rectangular.
//!
//! Tokens: `surface_container` ground, `outline` header rule and outer border,
//! `outline_variant` row hairlines, `surface_container_high` selected row, header ink
//! `on_surface_variant` (`primary` on the sorted column), cell ink `on_surface`
//! (`on_surface_variant` when muted), washes over `on_surface`; numeric cells
//! use the theme's monospace family. Unthemed, each falls back to the Glyph
//! dark constant. Not built: horizontal scrolling, resizing or reordering.

use std::cell::RefCell;
use std::rc::Rc;

use frust::accesskit::SortDirection;
use frust::authoring::text::{FontFamily, FontWeight, GenericSlot, TextStyle};
use frust::authoring::{
    Action, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, ErasedArgCallback, EventCtx,
    EventResult, InputEvent, Key, KeyEvent, LayoutCtx, Modifiers, NamedKey, PaintCtx, PaintScene,
    PointerEvent, PointerPhase, PointerSource, Role, SemanticsCtx, View, Widget,
};
use frust::{ChildKey, ListView, ScrollController, Theme};
use kurbo::{Point, Rect, RoundedRect, RoundedRectRadii, Shape, Size, Vec2};
use peniko::{Brush, Color};

use crate::list::{
    DIVIDER_WIDTH, GlyphLabel, INTRINSIC_WIDTH, PRESS_WASH_ALPHA, ROW_PAD_X, ROW_PAD_Y, meta_style,
    resolve_colors, resolve_press_base, sub_style, with_alpha,
};
use crate::press::presses;
use crate::slot::reconcile_view_slot;

/// The default header row height, in logical px.
const DEFAULT_HEADER_HEIGHT: f64 = 24.0;
/// One line of cell text, the band the default row height is built around.
const CELL_LINE_HEIGHT: f64 = 16.0;
/// The default body row height: one line of cell text inside the list's
/// vertical row padding.
const DEFAULT_ROW_HEIGHT: f64 = ROW_PAD_Y * 2.0 + CELL_LINE_HEIGHT;
/// The smallest row height the body accepts (its extent must be positive).
const MIN_ROW_HEIGHT: f64 = 1.0;
/// Horizontal padding inside every cell, either side; with the table's own
/// inset the first column's text starts at the list's row padding.
const CELL_PAD_X: f64 = ROW_PAD_X / 2.0;
/// The table's horizontal inset, either side.
const TABLE_INSET_X: f64 = ROW_PAD_X / 2.0;
/// The width a flex column is given before shrinking when its share would be
/// narrower.
const FLEX_MIN_WIDTH: f64 = 48.0;
/// Header letter spacing, in logical px.
const HEADER_TRACKING: f32 = 0.6;
/// The sort indicator's box width and height, and its gap to the title.
const SORT_MARK_W: f64 = 8.0;
const SORT_MARK_H: f64 = 4.0;
const SORT_MARK_GAP: f64 = 4.0;
/// The sort indicator's stroke width.
const SORT_MARK_STROKE: f64 = 1.5;
/// The hover wash alpha over `on_surface`: lighter than the press wash.
const HOVER_WASH_ALPHA: f32 = 0.03;
/// The stripe wash alpha over `on_surface` on odd rows.
const STRIPE_ALPHA: f32 = 0.025;
/// The keyboard focus ring's stroke width.
const FOCUS_RING_W: f64 = 1.5;
/// The outer border's stroke width.
const BORDER_W: f64 = 1.0;
/// The flattening tolerance of the stroked outlines.
const PATH_TOLERANCE: f64 = 0.1;

/// Glyph's UI face stack (IBM Plex Mono): the unthemed numeric family.
fn mono_face() -> FontFamily {
    FontFamily::stack_with_generic(["IBM Plex Mono"], GenericSlot::Monospace)
}

/// How a column takes its width. See the [module docs](self) for the order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TableWidth {
    /// Exactly this many logical px (shrunk only when fixed columns alone
    /// overflow the table).
    Fixed(f64),
    /// A share of what fixed and minimum columns leave, by weight.
    Flex(f64),
    /// At least this many logical px; grows into the rest when no flex column
    /// takes it.
    Min(f64),
}

/// A column's horizontal alignment, for its header title and its cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableAlign {
    /// Left-aligned.
    #[default]
    Start,
    /// Right-aligned.
    End,
    /// Centred.
    Center,
}

/// A column's sort direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableSort {
    Ascending,
    Descending,
}

impl TableSort {
    /// The state a press on column `column` asks for when the table is
    /// currently sorted by `current`: none, then ascending, then alternating.
    fn next(current: Option<(usize, TableSort)>, column: usize) -> TableSort {
        match current {
            Some((c, TableSort::Ascending)) if c == column => TableSort::Descending,
            _ => TableSort::Ascending,
        }
    }

    fn direction(self) -> SortDirection {
        match self {
            TableSort::Ascending => SortDirection::Ascending,
            TableSort::Descending => SortDirection::Descending,
        }
    }
}

/// One column of a [`GlyphTableView`]: its title and how it lays out.
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumn {
    title: String,
    width: TableWidth,
    align: TableAlign,
    sortable: bool,
    numeric: bool,
}

/// Create a column titled `title`: `Flex(1.0)` wide, start-aligned, unsorted.
pub fn table_column(title: impl Into<String>) -> TableColumn {
    TableColumn {
        title: title.into(),
        width: TableWidth::Flex(1.0),
        align: TableAlign::Start,
        sortable: false,
        numeric: false,
    }
}

impl TableColumn {
    /// Set how the column takes its width.
    pub fn width(mut self, width: TableWidth) -> Self {
        self.width = width;
        self
    }

    /// Set the alignment of the title and the cells.
    pub fn align(mut self, align: TableAlign) -> Self {
        self.align = align;
        self
    }

    /// Make the header a sort control (see [`GlyphTableView::on_sort`]).
    pub fn sortable(mut self, sortable: bool) -> Self {
        self.sortable = sortable;
        self
    }

    /// A numeric column: end-aligned, cell text in the theme's monospace face.
    pub fn numeric(mut self) -> Self {
        self.numeric = true;
        self.align = TableAlign::End;
        self
    }
}

/// What one cell shows.
enum CellSpec<State: 'static> {
    Text { text: String, muted: bool },
    View(AnyView<State>),
}

/// One cell of a [`GlyphTableView`], returned by its cell builder: text
/// ([`table_text`]) or any view ([`table_view`]).
pub struct TableCell<State: 'static> {
    spec: CellSpec<State>,
}

/// A text cell: one line, ellipsized to the column.
pub fn table_text<State: 'static>(text: impl Into<String>) -> TableCell<State> {
    TableCell {
        spec: CellSpec::Text {
            text: text.into(),
            muted: false,
        },
    }
}

/// A cell holding `view` (a badge, a status dot, a button), aligned like text
/// and vertically centred.
pub fn table_view<State: 'static>(view: impl View<State>) -> TableCell<State> {
    TableCell {
        spec: CellSpec::View(AnyView::new(view)),
    }
}

impl<State: 'static> TableCell<State> {
    /// Ink a text cell `on_surface_variant` instead of `on_surface`. No effect
    /// on a view cell.
    pub fn muted(mut self, on: bool) -> Self {
        if let CellSpec::Text { muted, .. } = &mut self.spec {
            *muted = on;
        }
        self
    }
}

/// The view-held cell builder.
type CellBuilder<State> = Rc<dyn Fn(usize, usize) -> TableCell<State>>;
/// A view-held, typed row-selection callback (erased on build).
type OnSelect<State> = Rc<dyn Fn(&mut State, usize)>;
/// A view-held, typed sort callback (erased on build).
type OnSort<State> = Rc<dyn Fn(&mut State, (usize, TableSort))>;
/// The column widths the table resolves at layout and its rows read.
type SharedWidths = Rc<RefCell<Vec<f64>>>;

/// A declarative Glyph data table. See the [module docs](self).
pub struct GlyphTableView<State: 'static> {
    columns: Rc<[TableColumn]>,
    row_count: usize,
    cell: CellBuilder<State>,
    sort: Option<(usize, TableSort)>,
    on_sort: Option<OnSort<State>>,
    selected: Option<usize>,
    on_select: Option<OnSelect<State>>,
    row_height: f64,
    header_height: f64,
    striped: bool,
    dividers: bool,
    border: bool,
    corner_radius: f64,
    empty: Option<AnyView<State>>,
    row_key: Option<Rc<dyn Fn(usize) -> u64>>,
}

/// Create a table of `row_count` rows over `columns`; `cell(row, column)`
/// builds a cell, and runs only for rows inside the visible window.
pub fn glyph_table<State: 'static>(
    columns: Vec<TableColumn>,
    row_count: usize,
    cell: impl Fn(usize, usize) -> TableCell<State> + 'static,
) -> GlyphTableView<State> {
    GlyphTableView {
        columns: columns.into(),
        row_count,
        cell: Rc::new(cell),
        sort: None,
        on_sort: None,
        selected: None,
        on_select: None,
        row_height: DEFAULT_ROW_HEIGHT,
        header_height: DEFAULT_HEADER_HEIGHT,
        striped: false,
        dividers: true,
        border: false,
        corner_radius: 0.0,
        empty: None,
        row_key: None,
    }
}

impl<State: 'static> GlyphTableView<State> {
    /// The current sort (controlled): the header at that column draws the
    /// direction indicator in accent ink.
    pub fn sort(mut self, sort: Option<(usize, TableSort)>) -> Self {
        self.sort = sort;
        self
    }

    /// Fire `on_sort(state, column, direction)` when a sortable header is
    /// pressed, with the next state in the cycle. The app sorts its data.
    pub fn on_sort<F: Fn(&mut State, usize, TableSort) + 'static>(mut self, on_sort: F) -> Self {
        self.on_sort = Some(Rc::new(move |s: &mut State, (c, d): (usize, TableSort)| {
            on_sort(s, c, d)
        }));
        self
    }

    /// The selected row (controlled), painted on the list's selected surface.
    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    /// Fire `on_select(state, row)` on a row press, and on Up/Down/Home/End
    /// while the table holds focus. Makes the table a Tab stop.
    pub fn on_select<F: Fn(&mut State, usize) + 'static>(mut self, on_select: F) -> Self {
        self.on_select = Some(Rc::new(on_select));
        self
    }

    /// The uniform body row height, in logical px.
    pub fn row_height(mut self, height: f64) -> Self {
        self.row_height = height;
        self
    }

    /// The header row height, in logical px. Default 24.
    pub fn header_height(mut self, height: f64) -> Self {
        self.header_height = height;
        self
    }

    /// Wash every other row. Default `false`.
    pub fn striped(mut self, striped: bool) -> Self {
        self.striped = striped;
        self
    }

    /// Draw a hairline under each row. Default `true`.
    pub fn dividers(mut self, dividers: bool) -> Self {
        self.dividers = dividers;
        self
    }

    /// Stroke a 1 px outline round the table, inside its bounds, following
    /// [`GlyphTableView::corner_radius`]. Default `false`.
    pub fn border(mut self, border: bool) -> Self {
        self.border = border;
        self
    }

    /// Round the table's corners, in logical px: the header and the body are
    /// clipped to the rounded shape. Clamped to half the shorter side; a
    /// negative or NaN radius is square. Default `0.0`.
    pub fn corner_radius(mut self, radius: f64) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Show `view`, centred in the body, while the table has no rows.
    pub fn empty(mut self, view: impl View<State>) -> Self {
        self.empty = Some(AnyView::new(view));
        self
    }

    /// Give rows a stable identity, so a row's widget (and its press state)
    /// follows the row across a re-sort instead of staying at the index.
    pub fn row_key<F: Fn(usize) -> u64 + 'static>(mut self, key: F) -> Self {
        self.row_key = Some(Rc::new(key));
        self
    }

    fn extent(&self) -> f64 {
        if self.row_height.is_finite() {
            self.row_height.max(MIN_ROW_HEIGHT)
        } else {
            DEFAULT_ROW_HEIGHT
        }
    }

    /// The requested corner radius, `0.0` for a negative or NaN one.
    fn radius(&self) -> f64 {
        self.corner_radius.max(0.0)
    }

    /// The empty view, while it shows.
    fn shown_empty(&self) -> Option<&AnyView<State>> {
        self.empty.as_ref().filter(|_| self.row_count == 0)
    }

    /// The body list, built over the widget's own width slot and controller,
    /// so every rebuild hands the list the same handles.
    fn body(&self, widths: &SharedWidths, controller: &ScrollController) -> ListView<State> {
        let cell = self.cell.clone();
        let template = RowTemplate {
            row_count: self.row_count,
            columns: self.columns.clone(),
            widths: widths.clone(),
            selected: self.selected,
            striped: self.striped,
            dividers: self.dividers,
            on_select: self.on_select.clone(),
        };
        let ncols = self.columns.len();
        let builder = move |index: usize| template.row(index, (0..ncols).map(|c| cell(index, c)));
        let list = match &self.row_key {
            Some(key) => {
                let key = key.clone();
                ListView::builder_keyed(
                    self.row_count,
                    self.extent(),
                    move |i| ChildKey::from(key(i)),
                    builder,
                )
            }
            None => ListView::builder(self.row_count, self.extent(), builder),
        };
        list.controller(controller.clone())
    }
}

/// Everything a body row shares with its siblings.
struct RowTemplate<State: 'static> {
    row_count: usize,
    columns: Rc<[TableColumn]>,
    widths: SharedWidths,
    selected: Option<usize>,
    striped: bool,
    dividers: bool,
    on_select: Option<OnSelect<State>>,
}

impl<State: 'static> RowTemplate<State> {
    fn row(
        &self,
        index: usize,
        cells: impl Iterator<Item = TableCell<State>>,
    ) -> TableRowView<State> {
        TableRowView {
            index,
            row_count: self.row_count,
            columns: self.columns.clone(),
            widths: self.widths.clone(),
            cells: cells.map(|c| c.spec).collect(),
            selected: self.selected == Some(index),
            striped: self.striped,
            dividers: self.dividers,
            on_select: self.on_select.clone(),
        }
    }
}

/// Resolve the column widths inside `available` logical px: fixed columns,
/// then minimums, then flex shares of the rest (a flex share narrower than
/// [`FLEX_MIN_WIDTH`] is raised to it). When that overflows, the minimum and
/// flex columns shrink proportionally into what the fixed ones leave; fixed
/// columns shrink only when they alone overflow. The sum never exceeds
/// `available`.
fn resolve_column_widths(columns: &[TableColumn], available: f64) -> Vec<f64> {
    let available = if available.is_finite() {
        available.max(0.0)
    } else {
        0.0
    };
    let mut widths = vec![0.0; columns.len()];
    let (mut fixed, mut mins, mut flex_weight) = (0.0, 0.0, 0.0);
    let (mut min_count, mut flex_count) = (0usize, 0usize);
    for (w, column) in widths.iter_mut().zip(columns) {
        match column.width {
            TableWidth::Fixed(px) => {
                *w = px.max(0.0);
                fixed += *w;
            }
            TableWidth::Min(px) => {
                *w = px.max(0.0);
                mins += *w;
                min_count += 1;
            }
            TableWidth::Flex(weight) => {
                flex_weight += weight.max(0.0);
                flex_count += 1;
            }
        }
    }
    let rest = (available - fixed - mins).max(0.0);
    for (w, column) in widths.iter_mut().zip(columns) {
        match column.width {
            TableWidth::Flex(weight) => {
                let share = if flex_weight > 0.0 {
                    rest * weight.max(0.0) / flex_weight
                } else {
                    rest / flex_count as f64
                };
                *w = share.max(FLEX_MIN_WIDTH);
            }
            TableWidth::Min(_) if flex_count == 0 => *w += rest / min_count as f64,
            _ => {}
        }
    }
    let total: f64 = widths.iter().sum();
    if total > available {
        let shrinkable = total - fixed;
        let room = available - fixed;
        let is_fixed = |c: &TableColumn| matches!(c.width, TableWidth::Fixed(_));
        for (w, column) in widths.iter_mut().zip(columns) {
            *w = match (is_fixed(column), room >= 0.0) {
                (false, true) if shrinkable > 0.0 => *w * room / shrinkable,
                (false, _) => 0.0,
                (true, true) => *w,
                (true, false) => *w * available / fixed,
            };
        }
    }
    widths
}

/// The left edge of each column, from the table's inset.
fn column_offsets(widths: &[f64]) -> Vec<f64> {
    let mut x = TABLE_INSET_X;
    widths
        .iter()
        .map(|w| {
            let at = x;
            x += w;
            at
        })
        .collect()
}

/// Where content `content_w` wide starts inside a box `box_w` wide at `x0`.
fn aligned_x(align: TableAlign, x0: f64, box_w: f64, content_w: f64) -> f64 {
    let slack = (box_w - content_w).max(0.0);
    match align {
        TableAlign::Start => x0,
        TableAlign::End => x0 + slack,
        TableAlign::Center => x0 + slack / 2.0,
    }
}

/// A cell's text style: the list's sub-line style, in the theme's monospace
/// family for a numeric column.
fn cell_style(theme: Option<&Theme>, ink: Color, numeric: bool) -> TextStyle {
    let style = sub_style(theme, ink);
    if numeric {
        style.with_family(theme.map_or_else(mono_face, Theme::monospace_family))
    } else {
        style
    }
}

/// Draw the sort indicator — a chevron pointing up (ascending) or down —
/// inside the [`SORT_MARK_W`] box whose left edge is `x`, centred on `cy`.
fn draw_sort_mark(scene: &mut dyn PaintScene, x: f64, cy: f64, sort: TableSort, ink: Color) {
    let half = SORT_MARK_H / 2.0;
    let (ends, tip) = match sort {
        TableSort::Ascending => (cy + half, cy - half),
        TableSort::Descending => (cy - half, cy + half),
    };
    let left = Point::new(x, ends);
    let mid = Point::new(x + SORT_MARK_W / 2.0, tip);
    let right = Point::new(x + SORT_MARK_W, ends);
    scene.stroke_line(left, mid, SORT_MARK_STROKE, ink);
    scene.stroke_line(mid, right, SORT_MARK_STROKE, ink);
}

/// Offset an absolute semantics `bounds` by the local rect `local`.
fn local_bounds(node: &mut frust::authoring::Node, local: Rect) {
    if let Some(mut b) = node.bounds() {
        let (x, y) = (b.x0, b.y0);
        b.x0 = x + local.x0;
        b.y0 = y + local.y0;
        b.x1 = x + local.x1;
        b.y1 = y + local.y1;
        node.set_bounds(b);
    }
}

// ---- Body rows -----------------------------------------------------------

/// One body row, built by the list's builder for a visible index.
struct TableRowView<State: 'static> {
    index: usize,
    row_count: usize,
    columns: Rc<[TableColumn]>,
    widths: SharedWidths,
    cells: Vec<CellSpec<State>>,
    selected: bool,
    striped: bool,
    dividers: bool,
    on_select: Option<OnSelect<State>>,
}

/// A row cell's retained content.
enum CellContent {
    Text { label: GlyphLabel, muted: bool },
    View(ChildPod),
}

/// A row cell: its content plus where the last layout put it (row-local).
struct RowCell {
    content: CellContent,
    origin: Point,
    size: Size,
}

impl RowCell {
    fn build<State: 'static>(spec: &CellSpec<State>, ctx: &mut BuildCtx<'_>) -> Self {
        let content = match spec {
            CellSpec::Text { text, muted } => CellContent::Text {
                label: GlyphLabel::single_line(text.clone()),
                muted: *muted,
            },
            CellSpec::View(view) => CellContent::View(frust::authoring::build_child(view, ctx)),
        };
        RowCell {
            content,
            origin: Point::ZERO,
            size: Size::ZERO,
        }
    }

    fn pod_mut(&mut self) -> Option<&mut ChildPod> {
        match &mut self.content {
            CellContent::View(pod) => Some(pod),
            CellContent::Text { .. } => None,
        }
    }
}

/// Tear down a view cell's pod (a text cell holds none).
fn teardown_cell<State: 'static>(
    spec: &CellSpec<State>,
    cell: &mut RowCell,
    ctx: &mut BuildCtx<'_>,
) {
    if let (CellSpec::View(view), CellContent::View(pod)) = (spec, &mut cell.content) {
        frust::authoring::teardown_child(view, pod, ctx);
    }
}

/// The retained widget for one body row.
struct TableRowWidget {
    index: usize,
    columns: Rc<[TableColumn]>,
    widths: SharedWidths,
    cells: Vec<RowCell>,
    /// The text cells joined with `", "`: the row's accessible label.
    label: String,
    /// Each text cell's content, by column (empty for a view cell).
    texts: Vec<String>,
    selected: bool,
    striped: bool,
    dividers: bool,
    on_select: Option<ErasedArgCallback<usize>>,
    /// The column edges from the last layout.
    col_x: Vec<f64>,
    col_w: Vec<f64>,
    size: Size,
    pressed: bool,
    captured: bool,
    hovered: bool,
}

fn cell_texts<State: 'static>(cells: &[CellSpec<State>]) -> Vec<String> {
    cells
        .iter()
        .map(|c| match c {
            CellSpec::Text { text, .. } => text.clone(),
            CellSpec::View(_) => String::new(),
        })
        .collect()
}

fn joined_label(texts: &[String]) -> String {
    let parts: Vec<&str> = texts
        .iter()
        .map(String::as_str)
        .filter(|t| !t.is_empty())
        .collect();
    parts.join(", ")
}

impl<State: 'static> View<State> for TableRowView<State> {
    type Element = TableRowWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> TableRowWidget {
        let texts = cell_texts(&self.cells);
        TableRowWidget {
            index: self.index,
            columns: self.columns.clone(),
            widths: self.widths.clone(),
            cells: self.cells.iter().map(|s| RowCell::build(s, ctx)).collect(),
            label: joined_label(&texts),
            texts,
            selected: self.selected,
            striped: self.striped,
            dividers: self.dividers,
            on_select: self
                .on_select
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            col_x: Vec::new(),
            col_w: Vec::new(),
            size: Size::ZERO,
            pressed: false,
            captured: false,
            hovered: false,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut TableRowWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if *prev.columns != *self.columns || prev.cells.len() != self.cells.len() {
            element.columns = self.columns.clone();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        element.widths = self.widths.clone();
        // A count change can put another row (or another column) under a
        // held press or the hover.
        let shifted = prev.row_count != self.row_count || prev.cells.len() != self.cells.len();
        if shifted && (element.pressed || element.captured || element.hovered) {
            element.pressed = false;
            element.captured = false;
            element.hovered = false;
            flags |= ChangeFlags::PAINT;
        }
        if prev.index != self.index
            || prev.selected != self.selected
            || prev.striped != self.striped
            || prev.dividers != self.dividers
        {
            element.index = self.index;
            element.selected = self.selected;
            element.striped = self.striped;
            element.dividers = self.dividers;
            flags |= ChangeFlags::PAINT;
        }
        flags |= reconcile_cells(&prev.cells, &self.cells, &mut element.cells, ctx);
        element.texts = cell_texts(&self.cells);
        element.label = joined_label(&element.texts);
        if self.on_select.is_none() && (element.captured || element.hovered) {
            element.captured = false;
            element.pressed = false;
            element.hovered = false;
            flags |= ChangeFlags::PAINT;
        }
        element.on_select = self
            .on_select
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        flags
    }

    fn teardown(&self, element: &mut TableRowWidget, ctx: &mut BuildCtx<'_>) {
        for (spec, cell) in self.cells.iter().zip(element.cells.iter_mut()) {
            teardown_cell(spec, cell, ctx);
        }
    }
}

/// Reconcile a row's cells by column: a text cell relabels when its text or
/// ink changes, a view cell diffs in place, and a kind change rebuilds.
fn reconcile_cells<State: 'static>(
    prev: &[CellSpec<State>],
    next: &[CellSpec<State>],
    cells: &mut Vec<RowCell>,
    ctx: &mut BuildCtx<'_>,
) -> ChangeFlags {
    let mut flags = ChangeFlags::NONE;
    for (c, prev_spec) in prev.iter().enumerate().skip(next.len()) {
        if let Some(cell) = cells.get_mut(c) {
            teardown_cell(prev_spec, cell, ctx);
        }
    }
    cells.truncate(next.len());
    for (c, spec) in next.iter().enumerate() {
        let Some(cell) = cells.get_mut(c) else {
            cells.push(RowCell::build(spec, ctx));
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            continue;
        };
        match (prev.get(c), spec, &mut cell.content) {
            (
                Some(CellSpec::Text { text: a, muted: am }),
                CellSpec::Text { text: b, muted: bm },
                CellContent::Text { .. },
            ) => {
                if a != b || am != bm {
                    *cell = RowCell::build(spec, ctx);
                    flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
                }
            }
            (Some(CellSpec::View(a)), CellSpec::View(b), CellContent::View(pod)) => {
                flags |= frust::authoring::rebuild_child(a, b, pod, ctx);
            }
            (prev_spec, _, _) => {
                if let Some(prev_spec) = prev_spec {
                    teardown_cell(prev_spec, cell, ctx);
                }
                *cell = RowCell::build(spec, ctx);
                flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
            }
        }
    }
    flags
}

impl TableRowWidget {
    fn contains(&self, pos: Point) -> bool {
        Rect::from_origin_size(Point::ORIGIN, self.size).contains(pos)
    }

    fn pods_mut(&mut self) -> impl Iterator<Item = &mut ChildPod> {
        self.cells.iter_mut().filter_map(RowCell::pod_mut)
    }

    /// Offer `event` to the view cells: a cell's live gesture first, then by
    /// hit test.
    fn route_to_cells(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if !event.is_broadcast()
            && !event.is_focus_routed()
            && let Some(pod) = self.pods_mut().find(|p| p.is_active())
        {
            return frust::authoring::route_event_single(pod, ctx, event);
        }
        let mut handled = EventResult::Ignored;
        for pod in self.pods_mut() {
            if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                handled = EventResult::Handled;
                if !event.is_broadcast() {
                    break;
                }
            }
        }
        handled
    }

    fn select(&mut self, ctx: &mut EventCtx) {
        if let Some(cb) = self.on_select.as_mut() {
            cb(ctx, self.index);
        }
        ctx.request_redraw();
    }

    fn pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        let inside = self.contains(p.position);
        match p.phase {
            PointerPhase::Down if presses(p) && self.on_select.is_some() && inside => {
                self.pressed = true;
                self.captured = true;
                ctx.capture_pointer();
                ctx.request_redraw();
                EventResult::Handled
            }
            PointerPhase::Move if self.on_select.is_some() => {
                if inside {
                    ctx.claim_hover();
                }
                if inside != self.hovered {
                    self.hovered = inside;
                    ctx.request_redraw();
                }
                EventResult::Ignored
            }
            _ => EventResult::Ignored,
        }
    }

    /// The captured press: the wash follows the pointer, an up inside selects.
    fn captured_pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> EventResult {
        let inside = self.contains(p.position);
        match p.phase {
            PointerPhase::Down => {}
            PointerPhase::Move => {
                if inside != self.pressed {
                    self.pressed = inside;
                    ctx.request_redraw();
                }
            }
            PointerPhase::Up => {
                self.captured = false;
                self.pressed = false;
                if inside {
                    self.select(ctx);
                }
                ctx.request_redraw();
            }
            PointerPhase::Cancel => {
                self.captured = false;
                self.pressed = false;
                ctx.request_redraw();
            }
        }
        EventResult::Handled
    }
}

impl Widget for TableRowWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let (_, _, _, _, _, ink, muted_ink) = resolve_colors(theme);
        let styles: Vec<(TextStyle, TextStyle)> = self
            .columns
            .iter()
            .map(|c| {
                (
                    cell_style(theme, ink, c.numeric),
                    cell_style(theme, muted_ink, c.numeric),
                )
            })
            .collect();

        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            INTRINSIC_WIDTH
        };
        let size = bc.constrain(Size::new(width, DEFAULT_ROW_HEIGHT));
        self.size = size;
        let shared = self.widths.borrow();
        self.col_w = if shared.len() == self.columns.len() {
            shared.clone()
        } else {
            // Laid out outside a table pass: resolve the same columns here.
            resolve_column_widths(&self.columns, width - TABLE_INSET_X * 2.0)
        };
        drop(shared);
        self.col_x = column_offsets(&self.col_w);

        for (c, cell) in self.cells.iter_mut().enumerate() {
            let Some(column) = self.columns.get(c) else {
                cell.size = Size::ZERO;
                continue;
            };
            let x0 = self.col_x[c] + CELL_PAD_X;
            let box_w = (self.col_w[c] - CELL_PAD_X * 2.0).max(0.0);
            cell.size = match &mut cell.content {
                CellContent::Text { label, muted } => {
                    let (plain, dim) = &styles[c];
                    let style = if *muted { dim } else { plain };
                    label.layout(ctx, style, Some(box_w as f32))
                }
                CellContent::View(pod) => {
                    pod.layout_child(ctx, &BoxConstraints::loose(Size::new(box_w, size.height)))
                }
            };
            cell.origin = Point::new(
                aligned_x(column.align, x0, box_w, cell.size.width),
                (size.height - cell.size.height) / 2.0,
            );
            if let CellContent::View(pod) = &mut cell.content {
                pod.set_origin(cell.origin);
            }
        }
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (_, _, divider, selected_bg, _, _, _) = resolve_colors(theme);
        let wash = resolve_press_base(theme);
        if !ctx.is_hovered() {
            self.hovered = false;
        }
        let o = ctx.origin();
        let size = ctx.size();
        if self.selected {
            scene.fill_rect(o, size, selected_bg);
        } else if self.striped && self.index % 2 == 1 {
            scene.fill_rect(o, size, with_alpha(wash, STRIPE_ALPHA));
        }
        if self.pressed {
            scene.fill_rect(o, size, with_alpha(wash, PRESS_WASH_ALPHA));
        } else if self.hovered {
            scene.fill_rect(o, size, with_alpha(wash, HOVER_WASH_ALPHA));
        }
        for cell in &mut self.cells {
            match &mut cell.content {
                CellContent::Text { label, .. } => label.paint(o + cell.origin.to_vec2(), scene),
                CellContent::View(pod) => pod.paint_child(ctx, scene),
            }
        }
        if self.dividers {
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
        if event.is_broadcast() {
            self.route_to_cells(ctx, event);
            if let InputEvent::Semantics(routed) = event
                && routed.action == Action::Click
                && ctx.semantics_slot() == Some(0)
                && self.on_select.is_some()
            {
                self.select(ctx);
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        let InputEvent::Pointer(p) = event else {
            return self.route_to_cells(ctx, event);
        };
        if self.captured {
            return self.captured_pointer(ctx, p);
        }
        if self.route_to_cells(ctx, event) == EventResult::Handled {
            if self.hovered {
                self.hovered = false;
                ctx.request_redraw();
            }
            return EventResult::Handled;
        }
        self.pointer(ctx, p)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let interactive = self.on_select.is_some();
        ctx.push_container(
            Role::Row,
            |node| {
                node.set_label(self.label.as_str());
                node.set_row_index(self.index + 1);
                if interactive || self.selected {
                    node.set_selected(self.selected);
                }
                if interactive {
                    node.add_action(Action::Click);
                }
            },
            |ctx| {
                for (c, cell) in self.cells.iter().enumerate() {
                    let (Some(&x), Some(&w)) = (self.col_x.get(c), self.col_w.get(c)) else {
                        continue;
                    };
                    let rect = Rect::new(x, 0.0, x + w, self.size.height);
                    match &cell.content {
                        CellContent::Text { .. } => {
                            ctx.push_node(Role::Cell, |node| {
                                node.set_label(self.texts[c].as_str());
                                node.set_column_index(c);
                                local_bounds(node, rect);
                            });
                        }
                        CellContent::View(pod) => {
                            ctx.push_container(
                                Role::Cell,
                                |node| {
                                    node.set_column_index(c);
                                    local_bounds(node, rect);
                                },
                                |ctx| pod.semantics_child(ctx),
                            );
                        }
                    }
                }
            },
        );
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        for cell in &self.cells {
            if let CellContent::View(pod) = &cell.content {
                visitor(pod);
            }
        }
    }
}

// ---- The table -----------------------------------------------------------

/// A header cell's retained title run and its laid-out placement.
struct HeaderCell {
    label: GlyphLabel,
    title: String,
    text_x: f64,
    size: Size,
}

impl HeaderCell {
    fn new(column: &TableColumn) -> Self {
        HeaderCell {
            label: GlyphLabel::single_line(column.title.to_uppercase()),
            title: column.title.clone(),
            text_x: 0.0,
            size: Size::ZERO,
        }
    }
}

/// The retained widget for a [`GlyphTableView`].
pub struct GlyphTableWidget {
    columns: Rc<[TableColumn]>,
    header: Vec<HeaderCell>,
    row_count: usize,
    row_height: f64,
    header_height: f64,
    border: bool,
    /// Never negative or NaN; clamped to the size at paint.
    corner_radius: f64,
    sort: Option<(usize, TableSort)>,
    on_sort: Option<ErasedArgCallback<(usize, TableSort)>>,
    selected: Option<usize>,
    on_select: Option<ErasedArgCallback<usize>>,
    /// The column widths, resolved at layout and read by every row.
    widths: SharedWidths,
    /// The column left edges from the last layout.
    col_x: Vec<f64>,
    /// The body list's scroll handle, kept for the life of the widget.
    controller: ScrollController,
    body: ChildPod,
    empty: Option<ChildPod>,
    size: Size,
    /// The sortable header a `Down` armed, and whether its wash shows.
    captured_header: Option<usize>,
    pressed_header: Option<usize>,
    hovered_header: Option<usize>,
    /// The row the last key moved to, until the next rebuild delivers the
    /// app's answer (several keys can land in one frame).
    key_cursor: Option<usize>,
}

impl<State: 'static> View<State> for GlyphTableView<State> {
    type Element = GlyphTableWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GlyphTableWidget {
        let widths: SharedWidths = Rc::new(RefCell::new(Vec::new()));
        let controller = ScrollController::new();
        let body = frust::authoring::build_child(&self.body(&widths, &controller), ctx);
        GlyphTableWidget {
            columns: self.columns.clone(),
            header: self.columns.iter().map(HeaderCell::new).collect(),
            row_count: self.row_count,
            row_height: self.extent(),
            header_height: self.header_height.max(0.0),
            border: self.border,
            corner_radius: self.radius(),
            sort: self.sort,
            on_sort: self
                .on_sort
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            selected: self.selected,
            on_select: self
                .on_select
                .as_ref()
                .map(frust::authoring::erase_callback_arg),
            widths,
            col_x: Vec::new(),
            controller,
            body,
            empty: self
                .shown_empty()
                .map(|v| frust::authoring::build_child(v, ctx)),
            size: Size::ZERO,
            captured_header: None,
            pressed_header: None,
            hovered_header: None,
            key_cursor: None,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GlyphTableWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if *prev.columns != *self.columns {
            element.columns = self.columns.clone();
            element.header = self.columns.iter().map(HeaderCell::new).collect();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.columns.len() != self.columns.len() {
            // Another column may now sit under the held press or the hover.
            element.captured_header = None;
            element.pressed_header = None;
            element.hovered_header = None;
        }
        if prev.sort != self.sort {
            element.sort = self.sort;
            // Header ink is baked at layout.
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.header_height != self.header_height || prev.extent() != self.extent() {
            element.header_height = self.header_height.max(0.0);
            element.row_height = self.extent();
            flags |= ChangeFlags::LAYOUT | ChangeFlags::PAINT;
        }
        if prev.selected != self.selected || prev.row_count != self.row_count {
            element.selected = self.selected;
            element.row_count = self.row_count;
            flags |= ChangeFlags::PAINT;
        }
        if prev.border != self.border || prev.radius() != self.radius() {
            element.border = self.border;
            element.corner_radius = self.radius();
            flags |= ChangeFlags::PAINT;
        }
        element.key_cursor = None;
        let (widths, controller) = (element.widths.clone(), element.controller.clone());
        flags |= frust::authoring::rebuild_child(
            &prev.body(&widths, &controller),
            &self.body(&widths, &controller),
            &mut element.body,
            ctx,
        );
        flags |= reconcile_view_slot(
            prev.shown_empty(),
            self.shown_empty(),
            &mut element.empty,
            ctx,
        );
        element.on_sort = self
            .on_sort
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        element.on_select = self
            .on_select
            .as_ref()
            .map(frust::authoring::erase_callback_arg);
        if element.on_sort.is_none() && element.captured_header.is_some() {
            element.captured_header = None;
            element.pressed_header = None;
            flags |= ChangeFlags::PAINT;
        }
        flags
    }

    fn teardown(&self, element: &mut GlyphTableWidget, ctx: &mut BuildCtx<'_>) {
        let body = self.body(&element.widths, &element.controller);
        frust::authoring::teardown_child(&body, &mut element.body, ctx);
        if let (Some(v), Some(p)) = (self.shown_empty(), element.empty.as_mut()) {
            frust::authoring::teardown_child(v, p, ctx);
        }
    }
}

impl GlyphTableWidget {
    fn sortable(&self, c: usize) -> bool {
        self.on_sort.is_some() && self.columns.get(c).is_some_and(|col| col.sortable)
    }

    /// Column `c`'s header rect: its hit target and its semantics bounds.
    fn header_rect(&self, c: usize) -> Option<Rect> {
        let x = *self.col_x.get(c)?;
        let w = *self.widths.borrow().get(c)?;
        Some(Rect::new(x, 0.0, x + w, self.header_height))
    }

    /// The header column under widget-local `pos`.
    fn header_hit(&self, pos: Point) -> Option<usize> {
        (0..self.columns.len()).find(|&c| self.header_rect(c).is_some_and(|r| r.contains(pos)))
    }

    fn pods_mut(&mut self) -> impl Iterator<Item = &mut ChildPod> {
        std::iter::once(&mut self.body).chain(self.empty.as_mut())
    }

    fn child_holds_focus(&self) -> bool {
        self.body.holds_live_focus() || self.empty.as_ref().is_some_and(ChildPod::holds_live_focus)
    }

    fn fire_sort(&mut self, ctx: &mut EventCtx, c: usize) {
        let next = TableSort::next(self.sort, c);
        if let Some(cb) = self.on_sort.as_mut() {
            cb(ctx, (c, next));
        }
        ctx.request_redraw();
    }

    /// Scroll the least amount that shows row `i` whole.
    fn reveal(&self, i: usize) {
        let view_h = self.controller.viewport_extent();
        if view_h <= 0.0 {
            return;
        }
        let offset = self.controller.offset();
        let top = i as f64 * self.row_height;
        let bottom = top + self.row_height;
        if top < offset {
            self.controller.jump_to(top);
        } else if bottom > offset + view_h {
            self.controller.jump_to(bottom - view_h);
        }
    }

    /// A key while the table itself holds focus.
    fn key(&mut self, ctx: &mut EventCtx, key: &KeyEvent) -> EventResult {
        if self.on_select.is_none() || self.row_count == 0 || key.modifiers != Modifiers::default()
        {
            return EventResult::Ignored;
        }
        let Key::Named(named) = &key.key else {
            return EventResult::Ignored;
        };
        let last = self.row_count - 1;
        let current = self.key_cursor.or(self.selected).map(|s| s.min(last));
        let next = match named {
            NamedKey::ArrowDown => current.map_or(0, |s| (s + 1).min(last)),
            NamedKey::ArrowUp => current.map_or(0, |s| s.saturating_sub(1)),
            NamedKey::Home => 0,
            NamedKey::End => last,
            _ => return EventResult::Ignored,
        };
        if Some(next) != current
            && let Some(cb) = self.on_select.as_mut()
        {
            cb(ctx, next);
        }
        self.key_cursor = Some(next);
        self.reveal(next);
        ctx.request_redraw();
        EventResult::Handled
    }

    /// A pointer event on the header, or `None` to pass it to the body.
    fn header_pointer(&mut self, ctx: &mut EventCtx, p: &PointerEvent) -> Option<EventResult> {
        if self.captured_header.is_none()
            && (self.body.is_active() || self.empty.as_ref().is_some_and(ChildPod::is_active))
        {
            // A body gesture keeps every event, wherever the pointer goes.
            return None;
        }
        if let Some(c) = self.captured_header {
            match p.phase {
                PointerPhase::Down => {}
                PointerPhase::Move => {
                    let pressed = (self.header_hit(p.position) == Some(c)).then_some(c);
                    if pressed != self.pressed_header {
                        self.pressed_header = pressed;
                        ctx.request_redraw();
                    }
                }
                PointerPhase::Up | PointerPhase::Cancel => {
                    let fire =
                        p.phase == PointerPhase::Up && self.header_hit(p.position) == Some(c);
                    self.captured_header = None;
                    self.pressed_header = None;
                    if fire {
                        self.fire_sort(ctx, c);
                    }
                    ctx.request_redraw();
                }
            }
            return Some(EventResult::Handled);
        }
        let in_header = p.position.y >= 0.0 && p.position.y < self.header_height;
        let hit = self.header_hit(p.position).filter(|&c| self.sortable(c));
        match p.phase {
            PointerPhase::Down if in_header => Some(match hit {
                Some(c) if presses(p) => {
                    self.captured_header = Some(c);
                    self.pressed_header = Some(c);
                    ctx.capture_pointer();
                    ctx.request_redraw();
                    EventResult::Handled
                }
                _ => EventResult::Ignored,
            }),
            PointerPhase::Move => {
                if hit != self.hovered_header {
                    self.hovered_header = hit;
                    ctx.request_redraw();
                }
                if hit.is_some() {
                    ctx.claim_hover();
                }
                in_header.then_some(EventResult::Ignored)
            }
            _ => None,
        }
    }

    fn paint_header(&mut self, ctx: &PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (_, border, _, _, accent, _, _) = resolve_colors(theme);
        let wash = resolve_press_base(theme);
        let o = ctx.origin();
        let cy = o.y + self.header_height / 2.0;
        for c in 0..self.columns.len() {
            let Some(rect) = self.header_rect(c) else {
                continue;
            };
            let alpha = if self.pressed_header == Some(c) {
                Some(PRESS_WASH_ALPHA)
            } else if self.hovered_header == Some(c) {
                Some(HOVER_WASH_ALPHA)
            } else {
                None
            };
            if let Some(alpha) = alpha {
                scene.fill_rect(
                    o + rect.origin().to_vec2(),
                    rect.size(),
                    with_alpha(wash, alpha),
                );
            }
            let cell = &self.header[c];
            let top = (self.header_height - cell.size.height) / 2.0;
            cell.label.paint(o + Vec2::new(cell.text_x, top), scene);
            if let Some((sc, dir)) = self.sort
                && sc == c
                && self.columns[c].sortable
            {
                let x = match self.columns[c].align {
                    TableAlign::End => cell.text_x - SORT_MARK_GAP - SORT_MARK_W,
                    _ => cell.text_x + cell.size.width + SORT_MARK_GAP,
                };
                draw_sort_mark(scene, o.x + x, cy, dir, accent);
            }
        }
        let y = o.y + self.header_height - DIVIDER_WIDTH / 2.0;
        scene.stroke_line(
            Point::new(o.x, y),
            Point::new(o.x + ctx.size().width, y),
            DIVIDER_WIDTH,
            border,
        );
    }

    /// The corner radius as painted: at most half the shorter side.
    fn painted_radius(&self, size: Size) -> f64 {
        self.corner_radius
            .min(size.width.min(size.height) / 2.0)
            .max(0.0)
    }

    /// Stroke the outer border, inset so it stays inside the table's bounds.
    fn paint_border(&self, ctx: &PaintCtx, scene: &mut dyn PaintScene, radius: f64, color: Color) {
        let half = BORDER_W / 2.0;
        let inset = Rect::from_origin_size(Point::ORIGIN, ctx.size()).inflate(-half, -half);
        if inset.width() <= 0.0 || inset.height() <= 0.0 {
            return;
        }
        // A zero-radius rounded rect still emits its (empty) corner curves.
        let path = if radius > 0.0 {
            RoundedRect::from_rect(inset, (radius - half).max(0.0)).to_path(PATH_TOLERANCE)
        } else {
            inset.to_path(PATH_TOLERANCE)
        };
        scene.stroke_path(ctx.origin(), &path, BORDER_W, &Brush::Solid(color));
    }

    /// The keyboard focus ring: round the selected row while it shows, else
    /// round the body. Where it meets the table's rounded bottom it follows
    /// the curve.
    fn paint_focus_ring(&self, ctx: &PaintCtx, scene: &mut dyn PaintScene, accent: Color) {
        let o = ctx.origin();
        let body = Rect::from_origin_size(self.body.origin(), self.body.size());
        let ring = self
            .selected
            .filter(|&i| i < self.row_count)
            .map(|i| {
                let top = body.y0 + i as f64 * self.row_height - self.controller.offset();
                Rect::new(body.x0, top, body.x1, top + self.row_height)
            })
            .filter(|r| r.y1 > body.y0 && r.y0 < body.y1)
            .unwrap_or(body);
        let half = FOCUS_RING_W / 2.0;
        let inset = ring.inflate(-half, -half);
        if inset.width() <= 0.0 || inset.height() <= 0.0 {
            return;
        }
        let radius = self.painted_radius(ctx.size());
        // A row scrolled partly past the bottom must not reach into the
        // rounded-off corners.
        if radius > 0.0 {
            scene.push_clip_rounded(o, ctx.size(), radius);
        }
        scene.push_clip(o + body.origin().to_vec2(), body.size());
        let local = Rect::from_origin_size(Point::ORIGIN, inset.size());
        let path = if radius > 0.0 && (ring.y1 - ctx.size().height).abs() < half {
            let corner = (radius - half).max(0.0);
            RoundedRect::from_rect(local, RoundedRectRadii::new(0.0, 0.0, corner, corner))
                .to_path(PATH_TOLERANCE)
        } else {
            local.to_path(PATH_TOLERANCE)
        };
        scene.stroke_path(
            o + inset.origin().to_vec2(),
            &path,
            FOCUS_RING_W,
            &Brush::Solid(accent),
        );
        scene.pop_clip();
        if radius > 0.0 {
            scene.pop_clip();
        }
    }
}

impl Widget for GlyphTableWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let theme = Theme::from_layout_ctx(ctx);
        let (_, _, _, _, accent, _, muted) = resolve_colors(theme);
        let header_style = |ink: Color| {
            meta_style(theme, ink)
                .with_weight(FontWeight::MEDIUM)
                .with_letter_spacing(HEADER_TRACKING)
        };
        let (plain, sorted) = (header_style(muted), header_style(accent));

        let width = if bc.max().width.is_finite() {
            bc.max().width
        } else {
            INTRINSIC_WIDTH
        };
        let widths = resolve_column_widths(&self.columns, width - TABLE_INSET_X * 2.0);
        self.col_x = column_offsets(&widths);

        for (c, (cell, column)) in self.header.iter_mut().zip(self.columns.iter()).enumerate() {
            let reserve = if column.sortable {
                SORT_MARK_W + SORT_MARK_GAP
            } else {
                0.0
            };
            let x0 = self.col_x[c] + CELL_PAD_X;
            let box_w = (widths[c] - CELL_PAD_X * 2.0 - reserve).max(0.0);
            let is_sorted = self.sort.is_some_and(|(sc, _)| sc == c);
            let style = if is_sorted { &sorted } else { &plain };
            cell.size = cell.label.layout(ctx, style, Some(box_w as f32));
            let start = if column.align == TableAlign::End {
                x0 + reserve
            } else {
                x0
            };
            cell.text_x = aligned_x(column.align, start, box_w, cell.size.width);
        }
        *self.widths.borrow_mut() = widths;

        let header_h = self.header_height;
        let max_h = bc.max().height;
        let bounded = max_h.is_finite();
        let body_bc = if bounded {
            BoxConstraints::tight(Size::new(width, (max_h - header_h).max(0.0)))
        } else {
            BoxConstraints::new(Size::new(width, 0.0), Size::new(width, f64::INFINITY))
        };
        let body_size = self.body.layout_child(ctx, &body_bc);
        self.body.set_origin(Point::new(0.0, header_h));
        let mut body_h = body_size.height;
        if let Some(pod) = self.empty.as_mut() {
            let room = if bounded { body_h } else { f64::INFINITY };
            let s = pod.layout_child(ctx, &BoxConstraints::loose(Size::new(width, room)));
            if !bounded {
                body_h = body_h.max(s.height + ROW_PAD_Y * 2.0);
            }
            pod.set_origin(Point::new(
                (width - s.width) / 2.0,
                header_h + (body_h - s.height) / 2.0,
            ));
        }
        let size = bc.constrain(Size::new(width, header_h + body_h));
        self.size = size;
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        let theme = Theme::from_paint_ctx(ctx);
        let (bg, outline, _, _, accent, _, _) = resolve_colors(theme);
        // A pointer that left the table sends no event: self-correct.
        if !ctx.is_hovered() {
            self.hovered_header = None;
        }
        let radius = self.painted_radius(ctx.size());
        if radius > 0.0 {
            scene.push_clip_rounded(ctx.origin(), ctx.size(), radius);
        }
        scene.fill_rect(ctx.origin(), ctx.size(), bg);
        self.paint_header(ctx, scene);
        self.body.paint_child(ctx, scene);
        if let Some(pod) = self.empty.as_mut() {
            pod.paint_child(ctx, scene);
        }
        if radius > 0.0 {
            scene.pop_clip();
        }
        // Over the content's edge, outside its clip.
        if self.border {
            self.paint_border(ctx, scene, radius, outline);
        }
        if self.on_select.is_some() && ctx.is_focused_for_ring() && !self.child_holds_focus() {
            self.paint_focus_ring(ctx, scene, accent);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if event.is_broadcast() {
            for pod in self.pods_mut() {
                frust::authoring::route_event_single(pod, ctx, event);
            }
            // Slot 0 is the table, slot 1 the header row, column `c` slot `c + 2`.
            if let InputEvent::Semantics(routed) = event
                && routed.action == Action::Click
                && let Some(c) = ctx
                    .semantics_slot()
                    .and_then(|s| (s as usize).checked_sub(2))
                && self.sortable(c)
            {
                self.fire_sort(ctx, c);
                return EventResult::Handled;
            }
            return EventResult::Ignored;
        }
        if event.is_focus_routed() {
            let child_focused = self.child_holds_focus();
            for pod in self.pods_mut() {
                if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                    return EventResult::Handled;
                }
            }
            return match event {
                InputEvent::Key(key) if ctx.has_focus() && !child_focused => self.key(ctx, key),
                _ => EventResult::Ignored,
            };
        }
        if let InputEvent::Pointer(p) = event
            && let Some(result) = self.header_pointer(ctx, p)
        {
            return result;
        }
        let mut result = EventResult::Ignored;
        for pod in self.pods_mut() {
            if frust::authoring::route_event_single(pod, ctx, event) == EventResult::Handled {
                result = EventResult::Handled;
                break;
            }
        }
        // A mouse press on the body takes focus for the arrow keys; a touch
        // tap leaves a focused field its session.
        if let InputEvent::Pointer(p) = event
            && p.phase == PointerPhase::Down
            && presses(p)
            && result == EventResult::Handled
            && self.on_select.is_some()
            && ctx.pointer_id().source == PointerSource::Mouse
        {
            ctx.request_focus();
        }
        result
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let focus_on_table = ctx.has_focus() && !self.child_holds_focus();
        let table = ctx.push_container(
            Role::Table,
            |node| {
                node.set_row_count(self.row_count + 1);
                node.set_column_count(self.columns.len());
            },
            |ctx| {
                ctx.push_container(
                    Role::Row,
                    |node| node.set_row_index(0),
                    |ctx| {
                        for (c, column) in self.columns.iter().enumerate() {
                            let rect = self.header_rect(c);
                            ctx.push_node(Role::ColumnHeader, |node| {
                                node.set_label(self.header[c].title.as_str());
                                node.set_column_index(c);
                                if let Some(rect) = rect {
                                    local_bounds(node, rect);
                                }
                                if self.sortable(c) {
                                    node.add_action(Action::Click);
                                }
                                if let Some((sc, dir)) = self.sort
                                    && sc == c
                                    && column.sortable
                                {
                                    node.set_sort_direction(dir.direction());
                                }
                            });
                        }
                    },
                );
                self.body.semantics_child(ctx);
                if let Some(pod) = &self.empty {
                    pod.semantics_child(ctx);
                }
            },
        );
        if focus_on_table {
            ctx.set_focused(table);
        }
    }

    /// A Tab stop while rows can be selected; a mouse press on a row also
    /// takes focus.
    fn is_focusable(&self) -> bool {
        self.on_select.is_some() && self.row_count > 0
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        visitor(&self.body);
        if let Some(pod) = &self.empty {
            visitor(pod);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frust::SizedBox;
    use frust::authoring::text::TextContext;
    use frust::authoring::{PointerButton, SemanticsUpdate};
    use frust_core::{DiscardScene, FrameTime, RenderRoot};
    use std::any::Any;
    use std::cell::Cell;

    const WIDTH: f64 = 400.0;
    const HEIGHT: f64 = 300.0;

    #[derive(Default)]
    struct Recorder {
        rects: Vec<(Point, Size, Color)>,
        strokes: Vec<(Point, Point, Color)>,
        glyph_colors: Vec<Color>,
    }

    impl PaintScene for Recorder {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.rects.push((o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.strokes.push((p0, p1, c));
        }
        fn draw_glyph_run(&mut self, run: frust::authoring::scene::GlyphRun) {
            if let Brush::Solid(c) = run.brush {
                self.glyph_colors.push(c);
            }
        }
    }

    #[derive(Default)]
    struct App {
        rows: usize,
        selected: Option<usize>,
        sort: Option<(usize, TableSort)>,
        selects: Vec<usize>,
        sorts: Vec<(usize, TableSort)>,
    }

    fn columns() -> Vec<TableColumn> {
        vec![
            table_column("Name").sortable(true),
            table_column("Pid")
                .numeric()
                .width(TableWidth::Fixed(80.0))
                .sortable(true),
            table_column("Cpu").width(TableWidth::Min(60.0)),
        ]
    }

    fn proc_cell(row: usize, column: usize) -> TableCell<App> {
        match column {
            0 => table_text(format!("proc{row}")),
            1 => table_text(format!("{}", 100 + row)),
            _ => table_text("1.0%").muted(true),
        }
    }

    fn table(app: &mut App) -> GlyphTableView<App> {
        glyph_table(columns(), app.rows, proc_cell)
            .sort(app.sort)
            .selected(app.selected)
            .on_sort(|a: &mut App, c, d| {
                a.sorts.push((c, d));
                a.sort = Some((c, d));
            })
            .on_select(|a: &mut App, r| {
                a.selects.push(r);
                a.selected = Some(r);
            })
    }

    type Logic = Box<dyn FnMut(&mut App) -> GlyphTableView<App>>;

    /// A whole app around one table: rebuild, layout and paint per frame.
    struct Rig {
        root: RenderRoot<App, GlyphTableView<App>>,
        app: App,
        logic: Logic,
        tcx: TextContext,
    }

    impl Rig {
        fn new(rows: usize, logic: impl FnMut(&mut App) -> GlyphTableView<App> + 'static) -> Self {
            Self::themed(rows, logic, None)
        }

        fn themed(
            rows: usize,
            logic: impl FnMut(&mut App) -> GlyphTableView<App> + 'static,
            theme: Option<Theme>,
        ) -> Self {
            let mut rig = Rig {
                root: RenderRoot::new(),
                app: App {
                    rows,
                    ..App::default()
                },
                logic: Box::new(logic),
                tcx: TextContext::new(),
            };
            if let Some(theme) = theme {
                rig.root.set_theme(Box::new(theme));
            }
            // The list plans its first window from a zero viewport; the
            // second frame materializes the measured one.
            rig.frame();
            rig.frame();
            rig
        }

        fn frame(&mut self) {
            self.root.rebuild(&mut self.logic, &mut self.app);
            self.root
                .layout_with_text(Size::new(WIDTH, HEIGHT), &mut self.tcx as &mut dyn Any);
            self.root.paint(&mut DiscardScene, FrameTime::ZERO);
        }

        fn event(&mut self, e: &InputEvent) {
            self.root.event(&mut self.app, e);
        }

        fn tap(&mut self, at: Point) {
            self.event(&ptr(PointerPhase::Down, at));
            self.event(&ptr(PointerPhase::Up, at));
            self.frame();
        }

        fn key(&mut self, named: NamedKey) {
            self.event(&InputEvent::Key(KeyEvent {
                key: Key::Named(named),
                modifiers: Modifiers::default(),
                repeat: false,
            }));
            self.frame();
        }

        fn painted(&mut self) -> Recorder {
            let mut rec = Recorder::default();
            self.root.paint(&mut rec, FrameTime::ZERO);
            rec
        }
    }

    fn ptr(phase: PointerPhase, p: Point) -> InputEvent {
        InputEvent::Pointer(frust_core::PointerEvent {
            phase,
            position: p,
            button: PointerButton::Primary,
        })
    }

    fn rect_of(n: &frust::authoring::Node) -> Rect {
        let b = n.bounds().expect("bounds");
        Rect::new(b.x0, b.y0, b.x1, b.y1)
    }

    fn header(
        update: &SemanticsUpdate,
        c: usize,
    ) -> (frust::authoring::NodeId, frust::authoring::Node) {
        update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::ColumnHeader && n.column_index() == Some(c))
            .map(|(id, n)| (*id, n.clone()))
            .unwrap_or_else(|| panic!("a column header {c}"))
    }

    fn body_row(update: &SemanticsUpdate, row: usize) -> frust::authoring::Node {
        update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Row && n.row_index() == Some(row + 1))
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| panic!("body row {row} is materialized"))
    }

    // ---- Column widths ------------------------------------------------------

    fn spec(width: TableWidth) -> TableColumn {
        table_column("c").width(width)
    }

    #[test]
    fn widths_take_fixed_then_minimums_then_flex_shares() {
        let cols = [
            spec(TableWidth::Fixed(100.0)),
            spec(TableWidth::Min(60.0)),
            spec(TableWidth::Flex(1.0)),
            spec(TableWidth::Flex(3.0)),
        ];
        assert_eq!(
            resolve_column_widths(&cols, 500.0),
            vec![100.0, 60.0, 85.0, 255.0]
        );
        // With no flex column, the minimums grow into the rest.
        let mins = [
            spec(TableWidth::Fixed(100.0)),
            spec(TableWidth::Min(50.0)),
            spec(TableWidth::Min(50.0)),
        ];
        assert_eq!(
            resolve_column_widths(&mins, 300.0),
            vec![100.0, 100.0, 100.0]
        );
        // All fixed leaves the rest unused.
        let fixed = [spec(TableWidth::Fixed(40.0)), spec(TableWidth::Fixed(60.0))];
        assert_eq!(resolve_column_widths(&fixed, 300.0), vec![40.0, 60.0]);
    }

    #[test]
    fn a_narrow_table_shrinks_minimum_and_flex_columns_and_never_overflows() {
        let cols = [
            spec(TableWidth::Fixed(100.0)),
            spec(TableWidth::Min(200.0)),
            spec(TableWidth::Flex(1.0)),
        ];
        let w = resolve_column_widths(&cols, 250.0);
        assert_eq!(w[0], 100.0, "a fixed column keeps its width while it fits");
        // The minimum (200) and the flex floor (48) share the 150 left, pro rata.
        assert!((w[1] - 200.0 * 150.0 / 248.0).abs() < 1e-9);
        assert!((w[2] - FLEX_MIN_WIDTH * 150.0 / 248.0).abs() < 1e-9);

        // Fixed columns alone overflowing: they shrink, the rest get nothing.
        let wide = [spec(TableWidth::Fixed(300.0)), spec(TableWidth::Min(50.0))];
        assert_eq!(resolve_column_widths(&wide, 200.0), vec![200.0, 0.0]);

        for available in (0..=60).map(|i| i as f64 * 10.0) {
            let sum: f64 = resolve_column_widths(&cols, available).iter().sum();
            assert!(sum <= available + 1e-9, "{sum} > {available}");
        }
        assert!(resolve_column_widths(&cols, -5.0).iter().all(|w| *w == 0.0));
    }

    // ---- Header and body ----------------------------------------------------

    #[test]
    fn header_and_body_columns_line_up() {
        let rig = Rig::new(20, table);
        let update = rig.root.semantics();
        for c in 0..3 {
            let head = rect_of(&header(&update, c).1);
            let cells: Vec<Rect> = update
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::Cell && n.column_index() == Some(c))
                .map(|(_, n)| rect_of(n))
                .collect();
            assert!(cells.len() >= 5, "column {c} has visible cells");
            for cell in cells {
                assert!((cell.x0 - head.x0).abs() < 1e-9 && (cell.x1 - head.x1).abs() < 1e-9);
            }
        }
        // The columns span the table inside its inset.
        let first = rect_of(&header(&update, 0).1);
        let last = rect_of(&header(&update, 2).1);
        assert_eq!(first.x0, TABLE_INSET_X);
        assert!((last.x1 - (WIDTH - TABLE_INSET_X)).abs() < 1e-9);
        assert_eq!(rect_of(&header(&update, 1).1).width(), 80.0);
    }

    #[test]
    fn the_header_stays_put_while_the_body_scrolls() {
        let mut rig = Rig::new(200, table);
        let before = rect_of(&header(&rig.root.semantics(), 0).1);
        rig.event(&InputEvent::Scroll {
            position: Point::new(100.0, 150.0),
            delta: frust::authoring::ScrollDelta::Pixels(0.0, 400.0),
        });
        rig.frame();
        let update = rig.root.semantics();
        assert_eq!(rect_of(&header(&update, 0).1), before);
        assert!(
            update
                .nodes
                .iter()
                .all(|(_, n)| !(n.role() == Role::Row && n.row_index() == Some(1))),
            "row 0 scrolled out of the window"
        );
    }

    /// A row view built outside a table, for row-level layout and paint.
    fn row_view(
        index: usize,
        columns: Vec<TableColumn>,
        cells: Vec<TableCell<()>>,
    ) -> TableRowView<()> {
        RowTemplate {
            row_count: 10,
            columns: columns.into(),
            widths: Rc::new(RefCell::new(Vec::new())),
            selected: None,
            striped: false,
            dividers: true,
            on_select: None,
        }
        .row(index, cells.into_iter())
    }

    fn build_row(view: &TableRowView<()>) -> TableRowWidget {
        let mut counter = 0u64;
        View::<()>::build(view, &mut BuildCtx::new(&mut counter))
    }

    fn layout_row(w: &mut TableRowWidget, theme: Option<&Theme>) -> Size {
        let mut tcx = TextContext::new();
        let mut lctx = match theme {
            Some(t) => {
                LayoutCtx::with_resources(Some(&mut tcx as &mut dyn Any), Some(t as &dyn Any))
            }
            None => LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
        };
        w.layout(
            &mut lctx,
            &BoxConstraints::tight(Size::new(WIDTH, DEFAULT_ROW_HEIGHT)),
        )
    }

    fn paint_row(w: &mut TableRowWidget, size: Size, theme: Option<&Theme>) -> Recorder {
        let mut rec = Recorder::default();
        let mut ctx = match theme {
            Some(t) => PaintCtx::new(Point::ZERO, size).with_theme(t),
            None => PaintCtx::new(Point::ZERO, size),
        };
        w.paint(&mut ctx, &mut rec);
        rec
    }

    #[test]
    fn end_alignment_puts_text_and_views_against_the_column_edge() {
        let cols = vec![
            table_column("a").align(TableAlign::Start),
            table_column("b").numeric(),
            table_column("c").align(TableAlign::End),
            table_column("d").align(TableAlign::Center),
        ];
        let view = row_view(
            0,
            cols,
            vec![
                table_text("left"),
                table_text("42"),
                table_view(SizedBox::<()>(Some(20.0), Some(10.0))),
                table_text("mid"),
            ],
        );
        let mut w = build_row(&view);
        let size = layout_row(&mut w, None);
        let edge = |c: usize| {
            (
                w.col_x[c] + CELL_PAD_X,
                w.col_x[c] + w.col_w[c] - CELL_PAD_X,
            )
        };
        let right = |c: usize| w.cells[c].origin.x + w.cells[c].size.width;

        assert_eq!(w.cells[0].origin.x, edge(0).0, "start");
        assert!(
            (right(1) - edge(1).1).abs() < 1e-6,
            "numeric text ends at the edge"
        );
        assert!(
            (right(2) - edge(2).1).abs() < 1e-6,
            "an end-aligned view too"
        );
        let CellContent::View(pod) = &w.cells[2].content else {
            panic!("a view cell")
        };
        assert_eq!(
            pod.origin().y,
            (size.height - 10.0) / 2.0,
            "centred vertically"
        );
        let mid = w.cells[3].origin.x + w.cells[3].size.width / 2.0;
        assert!(
            (mid - (edge(3).0 + edge(3).1) / 2.0).abs() < 1e-6,
            "centred"
        );
    }

    #[test]
    fn long_cell_text_ellipsizes_to_one_line() {
        let cols = vec![
            table_column("a").width(TableWidth::Fixed(90.0)),
            table_column("b"),
        ];
        let long = "a very long process name that cannot fit ".repeat(6);
        let mut short = build_row(&row_view(
            0,
            cols.clone(),
            vec![table_text("x"), table_text("y")],
        ));
        let mut w = build_row(&row_view(0, cols, vec![table_text(long), table_text("y")]));
        layout_row(&mut short, None);
        layout_row(&mut w, None);
        let box_w = 90.0 - CELL_PAD_X * 2.0;
        assert!(
            w.cells[0].size.width <= box_w + 1e-3,
            "kept inside its column"
        );
        assert!(
            (w.cells[0].size.height - short.cells[0].size.height).abs() < 1e-6,
            "one line, not wrapped"
        );
        assert!(w.cells[0].origin.x + w.cells[0].size.width < w.col_x[1]);
    }

    #[test]
    fn stripes_wash_odd_rows_and_dividers_draw_a_hairline() {
        let (_, _, divider, _, _, _, _) = resolve_colors(None);
        let stripe = with_alpha(resolve_press_base(None), STRIPE_ALPHA);
        let striped = |index: usize, striped: bool, dividers: bool| {
            let mut view = row_view(index, vec![table_column("a")], vec![table_text("x")]);
            view.striped = striped;
            view.dividers = dividers;
            let mut w = build_row(&view);
            let size = layout_row(&mut w, None);
            paint_row(&mut w, size, None)
        };
        let has_stripe = |rec: &Recorder| rec.rects.iter().any(|r| r.2 == stripe);
        let has_hairline = |rec: &Recorder| rec.strokes.iter().any(|s| s.2 == divider);

        assert!(has_stripe(&striped(1, true, true)));
        assert!(!has_stripe(&striped(0, true, true)), "even rows stay plain");
        assert!(!has_stripe(&striped(1, false, true)), "off by default");
        let rec = striped(0, false, true);
        assert!(has_hairline(&rec));
        let line = rec.strokes.iter().find(|s| s.2 == divider).unwrap();
        assert!(
            line.0.y > DEFAULT_ROW_HEIGHT - DIVIDER_WIDTH - 1e-9 && line.0.y < DEFAULT_ROW_HEIGHT
        );
        assert!(!has_hairline(&striped(0, false, false)));
    }

    // ---- Sorting ------------------------------------------------------------

    #[test]
    fn a_sortable_header_cycles_none_ascending_descending_ascending() {
        let mut rig = Rig::new(5, table);
        let name = rect_of(&header(&rig.root.semantics(), 0).1).center();
        let pid = rect_of(&header(&rig.root.semantics(), 1).1).center();
        let cpu = rect_of(&header(&rig.root.semantics(), 2).1).center();

        rig.tap(name);
        rig.tap(name);
        rig.tap(name);
        assert_eq!(
            rig.app.sorts,
            vec![
                (0, TableSort::Ascending),
                (0, TableSort::Descending),
                (0, TableSort::Ascending)
            ]
        );
        rig.tap(pid);
        assert_eq!(
            rig.app.sorts[3],
            (1, TableSort::Ascending),
            "a new column starts ascending"
        );
        rig.tap(cpu);
        assert_eq!(rig.app.sorts.len(), 4, "a plain header is not a control");
        assert!(rig.app.selects.is_empty(), "a header press selects no row");
    }

    #[test]
    fn a_release_off_the_pressed_header_does_not_sort() {
        let mut rig = Rig::new(5, table);
        let name = rect_of(&header(&rig.root.semantics(), 0).1).center();
        let pid = rect_of(&header(&rig.root.semantics(), 1).1).center();
        rig.event(&ptr(PointerPhase::Down, name));
        rig.event(&ptr(PointerPhase::Move, pid));
        rig.event(&ptr(PointerPhase::Up, pid));
        assert!(rig.app.sorts.is_empty());
    }

    fn sort_marks(rec: &Recorder, ink: Color) -> Vec<(Point, Point)> {
        rec.strokes
            .iter()
            .filter(|s| s.2 == ink && s.0.y < DEFAULT_HEADER_HEIGHT)
            .map(|s| (s.0, s.1))
            .collect()
    }

    #[test]
    fn the_sorted_header_draws_its_direction_in_accent_ink() {
        let (_, _, _, _, accent, _, muted) = resolve_colors(None);
        let mut rig = Rig::new(5, table);
        assert!(
            sort_marks(&rig.painted(), accent).is_empty(),
            "unsorted: no mark"
        );

        rig.app.sort = Some((0, TableSort::Ascending));
        rig.frame();
        let rec = rig.painted();
        let up = sort_marks(&rec, accent);
        assert_eq!(up.len(), 2, "a two-stroke chevron");
        let (ends, tip) = (up[0].0.y, up[0].1.y);
        assert!(tip < ends, "ascending points up");
        let name = rect_of(&header(&rig.root.semantics(), 0).1);
        assert!(
            up.iter().all(|(a, b)| name.x0 < a.x && b.x < name.x1),
            "inside its header"
        );
        assert!(
            rec.glyph_colors.contains(&accent),
            "the sorted title takes accent ink"
        );
        assert!(rec.glyph_colors.contains(&muted), "the others stay muted");

        rig.app.sort = Some((1, TableSort::Descending));
        rig.frame();
        let down = sort_marks(&rig.painted(), accent);
        assert_eq!(down.len(), 2);
        assert!(down[0].1.y > down[0].0.y, "descending points down");
        let pid = rect_of(&header(&rig.root.semantics(), 1).1);
        assert!(down.iter().all(|(a, _)| a.x > pid.x0 && a.x < pid.x1));
    }

    #[test]
    fn an_accessibility_click_on_a_sortable_header_fires_on_sort() {
        let mut rig = Rig::new(5, table);
        let update = rig.root.semantics();
        let (name_id, name) = header(&update, 0);
        let (cpu_id, cpu) = header(&update, 2);
        assert!(name.supports_action(Action::Click));
        assert!(
            !cpu.supports_action(Action::Click),
            "a plain header is no button"
        );

        rig.root
            .perform_accessibility_action(&mut rig.app, name_id, Action::Click);
        assert_eq!(rig.app.sorts, vec![(0, TableSort::Ascending)]);
        rig.root
            .perform_accessibility_action(&mut rig.app, cpu_id, Action::Click);
        assert_eq!(rig.app.sorts.len(), 1);
    }

    #[test]
    fn a_header_s_semantics_bounds_are_its_hit_rect() {
        let mut rig = Rig::new(5, table);
        let pid = rect_of(&header(&rig.root.semantics(), 1).1);
        assert_eq!(pid.height(), DEFAULT_HEADER_HEIGHT);
        // Just inside each edge sorts; just outside hits the neighbour.
        rig.tap(Point::new(pid.x0 + 0.5, pid.center().y));
        rig.tap(Point::new(pid.x1 - 0.5, pid.center().y));
        assert_eq!(rig.app.sorts.iter().filter(|s| s.0 == 1).count(), 2);
        rig.tap(Point::new(pid.x1 + 0.5, pid.center().y));
        assert_eq!(rig.app.sorts.len(), 2, "past the edge is the plain column");
    }

    // ---- Selection ----------------------------------------------------------

    #[test]
    fn a_row_tap_selects_it_and_paints_the_selected_surface() {
        let (_, _, _, selected_bg, _, _, _) = resolve_colors(None);
        let mut rig = Rig::new(30, table);
        let row2 = rect_of(&body_row(&rig.root.semantics(), 2));
        rig.tap(row2.center());
        assert_eq!(rig.app.selects, vec![2]);
        let update = rig.root.semantics();
        assert_eq!(body_row(&update, 2).is_selected(), Some(true));
        assert_eq!(body_row(&update, 1).is_selected(), Some(false));
        let rec = rig.painted();
        let fill = rec
            .rects
            .iter()
            .find(|r| r.2 == selected_bg)
            .expect("the selected surface");
        assert!((fill.0.y - row2.y0).abs() < 1e-6 && (fill.1.height - row2.height()).abs() < 1e-6);
    }

    #[test]
    fn arrows_home_and_end_move_the_selection_while_focused() {
        let mut rig = Rig::new(50, table);
        // A mouse press on a row selects it and takes focus.
        rig.tap(rect_of(&body_row(&rig.root.semantics(), 2)).center());
        assert!(rig.root.is_focus_active(), "the press focused the table");
        rig.key(NamedKey::ArrowDown);
        rig.key(NamedKey::ArrowDown);
        rig.key(NamedKey::ArrowUp);
        assert_eq!(rig.app.selects, vec![2, 3, 4, 3]);
        rig.key(NamedKey::Enter);
        assert_eq!(rig.app.selects.len(), 4, "Enter does nothing by default");
        rig.key(NamedKey::Home);
        rig.key(NamedKey::ArrowUp);
        assert_eq!(
            rig.app.selects,
            vec![2, 3, 4, 3, 0],
            "Up at the top stays put"
        );

        rig.key(NamedKey::End);
        assert_eq!(rig.app.selects.last(), Some(&49));
        // Kept in view: the last row is materialized and on screen.
        rig.frame();
        let update = rig.root.semantics();
        let last = rect_of(&body_row(&update, 49));
        assert!(last.y1 <= HEIGHT + 1e-6 && last.y0 >= DEFAULT_HEADER_HEIGHT - 1e-6);
        rig.key(NamedKey::Home);
        rig.frame();
        let first = rect_of(&body_row(&rig.root.semantics(), 0));
        assert!(
            (first.y0 - DEFAULT_HEADER_HEIGHT).abs() < 1e-6,
            "scrolled back up"
        );
    }

    #[test]
    fn a_keyed_table_selects_and_follows_its_rows() {
        fn logic(app: &mut App) -> GlyphTableView<App> {
            table(app).row_key(|i| 1000 + i as u64)
        }
        let mut rig = Rig::new(40, logic);
        rig.tap(rect_of(&body_row(&rig.root.semantics(), 1)).center());
        assert_eq!(rig.app.selects, vec![1]);
        rig.key(NamedKey::End);
        rig.frame();
        let last = rect_of(&body_row(&rig.root.semantics(), 39));
        assert!(
            last.y1 <= HEIGHT + 1e-6,
            "the keyed list scrolled the row in"
        );
    }

    #[test]
    fn keys_in_one_frame_step_from_the_last_key() {
        let mut rig = Rig::new(10, table);
        rig.event(&InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::Tab),
            modifiers: Modifiers::default(),
            repeat: false,
        }));
        assert!(rig.root.is_focus_active(), "the table is a Tab stop");
        let down = InputEvent::Key(KeyEvent {
            key: Key::Named(NamedKey::ArrowDown),
            modifiers: Modifiers::default(),
            repeat: true,
        });
        rig.event(&down);
        rig.event(&down);
        rig.event(&down);
        assert_eq!(rig.app.selects, vec![0, 1, 2]);
    }

    #[test]
    fn keys_do_nothing_without_focus() {
        let mut rig = Rig::new(10, table);
        rig.key(NamedKey::ArrowDown);
        assert!(rig.app.selects.is_empty());
    }

    #[test]
    fn only_a_selectable_table_with_rows_is_focusable() {
        let build = |view: GlyphTableView<App>| {
            let mut counter = 0u64;
            View::<App>::build(&view, &mut BuildCtx::new(&mut counter))
        };
        assert!(
            build(table(&mut App {
                rows: 3,
                ..App::default()
            }))
            .is_focusable()
        );
        assert!(!build(table(&mut App::default())).is_focusable(), "no rows");
        assert!(!build(glyph_table(columns(), 3, proc_cell)).is_focusable());
    }

    // ---- Virtualization and the empty view --------------------------------

    #[test]
    fn ten_thousand_rows_build_only_the_visible_window() {
        let calls = Rc::new(Cell::new(0usize));
        let counted = calls.clone();
        let mut rig = Rig::new(10_000, move |app: &mut App| {
            let calls = counted.clone();
            glyph_table(columns(), app.rows, move |r, c| {
                calls.set(calls.get() + 1);
                proc_cell(r, c)
            })
            .on_select(|a: &mut App, r| a.selected = Some(r))
        });
        let visible = (HEIGHT - DEFAULT_HEADER_HEIGHT) / DEFAULT_ROW_HEIGHT;
        let update = rig.root.semantics();
        let rows = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Row)
            .count()
            - 1;
        assert!(rows as f64 >= visible.floor(), "the visible rows are built");
        assert!(rows < 20, "{rows} rows materialized");
        // Two frames, each diffing the window against the previous one.
        assert!(calls.get() < 200, "{} cell-builder calls", calls.get());

        let before = calls.get();
        rig.frame();
        assert!(calls.get() - before < 300, "a steady frame stays windowed");
        assert_eq!(
            update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Table)
                .unwrap()
                .1
                .row_count(),
            Some(10_001)
        );
    }

    #[test]
    fn the_empty_view_shows_only_while_there_are_no_rows() {
        fn logic(app: &mut App) -> GlyphTableView<App> {
            table(app).empty(SizedBox::<App>(Some(64.0), Some(20.0)))
        }
        let empty_box = |rig: &Rig| {
            rig.root
                .inspect()
                .into_iter()
                .find(|n| n.type_name.contains("SizedBox"))
                .map(|n| n.bounds)
        };
        let mut rig = Rig::new(0, logic);
        let b = empty_box(&rig).expect("the empty view shows with no rows");
        assert_eq!(b.size(), Size::new(64.0, 20.0));
        assert!((b.center().x - WIDTH / 2.0).abs() < 1e-6);
        let body_mid = (DEFAULT_HEADER_HEIGHT + HEIGHT) / 2.0;
        assert!(
            (b.center().y - body_mid).abs() < 1e-6,
            "centred in the body"
        );

        rig.app.rows = 3;
        rig.frame();
        assert!(empty_box(&rig).is_none(), "rows replace it");
        rig.app.rows = 0;
        rig.frame();
        assert!(empty_box(&rig).is_some(), "and it returns");
    }

    // ---- Semantics and theme ------------------------------------------------

    #[test]
    fn semantics_is_a_table_of_a_header_row_and_labelled_rows() {
        let mut rig = Rig::new(4, table);
        rig.app.sort = Some((1, TableSort::Descending));
        rig.app.selected = Some(1);
        rig.frame();
        let update = rig.root.semantics();
        let (_, t) = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Table)
            .expect("a Table node");
        assert_eq!((t.row_count(), t.column_count()), (Some(5), Some(3)));

        let head_row = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Row && n.row_index() == Some(0))
            .expect("the header row");
        assert_eq!(head_row.1.children().len(), 3);
        let (_, pid) = header(&update, 1);
        assert_eq!(pid.label(), Some("Pid"));
        assert_eq!(pid.sort_direction(), Some(SortDirection::Descending));
        assert_eq!(header(&update, 0).1.sort_direction(), None);

        let row = body_row(&update, 1);
        assert_eq!(row.label(), Some("proc1, 101, 1.0%"));
        assert_eq!(row.is_selected(), Some(true));
        assert!(row.supports_action(Action::Click));
        assert_eq!(row.children().len(), 3, "a cell node per column");
    }

    #[test]
    fn an_accessibility_click_on_a_row_selects_it() {
        let mut rig = Rig::new(4, table);
        let update = rig.root.semantics();
        let id = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::Row && n.row_index() == Some(3))
            .map(|(id, _)| *id)
            .expect("row 2");
        rig.root
            .perform_accessibility_action(&mut rig.app, id, Action::Click);
        assert_eq!(rig.app.selects, vec![2]);
    }

    #[test]
    fn a_non_baseline_theme_reaches_the_header_rows_and_cells() {
        let sentinel = Color::from_rgb8(0x12, 0x34, 0x56);
        let surface = Color::from_rgb8(0x21, 0x43, 0x65);
        let mut theme = crate::baseline();
        for scheme in [&mut theme.light, &mut theme.dark] {
            scheme.primary = sentinel;
            scheme.surface_container_high = surface;
        }
        let mut rig = Rig::themed(5, table, Some(theme));
        rig.app.sort = Some((0, TableSort::Ascending));
        rig.app.selected = Some(1);
        rig.frame();
        let rec = rig.painted();
        assert_eq!(
            sort_marks(&rec, sentinel).len(),
            2,
            "the mark takes the themed accent"
        );
        assert!(
            rec.glyph_colors.contains(&sentinel),
            "so does the sorted title"
        );
        assert!(
            rec.rects.iter().any(|r| r.2 == surface),
            "the themed selected surface"
        );
        let (_, _, _, baseline_surface, baseline_accent, _, _) = resolve_colors(None);
        assert!(sort_marks(&rec, baseline_accent).is_empty());
        assert!(rec.rects.iter().all(|r| r.2 != baseline_surface));
    }

    // ---- Rebuild hygiene ----------------------------------------------------

    #[test]
    fn a_column_count_change_drops_a_held_header_press() {
        let mut counter = 0u64;
        let a = table(&mut App {
            rows: 3,
            ..App::default()
        });
        let mut w = View::<App>::build(&a, &mut BuildCtx::new(&mut counter));
        let mut tcx = TextContext::new();
        w.layout(
            &mut LayoutCtx::with_text_context(&mut tcx as &mut dyn Any),
            &BoxConstraints::tight(Size::new(WIDTH, HEIGHT)),
        );
        let mut app = App::default();
        let at = w.header_rect(0).unwrap().center();
        let sa: &mut dyn Any = &mut app;
        let mut ctx = EventCtx::new(sa, Point::ZERO, Size::new(WIDTH, HEIGHT));
        w.event(&mut ctx, &ptr(PointerPhase::Down, at));
        assert_eq!(w.captured_header, Some(0));

        let b = glyph_table(vec![table_column("Only")], 3, |_, _| table_text("x"))
            .on_sort(|_: &mut App, _, _| {});
        View::<App>::rebuild(&b, &a, &mut w, &mut BuildCtx::new(&mut counter));
        assert_eq!((w.captured_header, w.pressed_header), (None, None));
    }

    #[test]
    fn a_row_count_change_drops_a_row_s_held_press_and_hover() {
        let mut view = row_view(0, vec![table_column("a")], vec![table_text("x")]);
        view.on_select = Some(Rc::new(|_: &mut (), _| {}));
        let mut w = build_row(&view);
        let size = layout_row(&mut w, None);
        let mut state = ();
        let sa: &mut dyn Any = &mut state;
        let mut ctx = EventCtx::new(sa, Point::ZERO, size);
        w.event(&mut ctx, &ptr(PointerPhase::Down, Point::new(20.0, 10.0)));
        assert!(w.pressed && w.captured);

        let mut next = row_view(0, vec![table_column("a")], vec![table_text("x")]);
        next.on_select = view.on_select.clone();
        next.row_count = 11;
        let mut counter = 0u64;
        let flags = View::<()>::rebuild(&next, &view, &mut w, &mut BuildCtx::new(&mut counter));
        assert!(!w.pressed && !w.captured && !w.hovered);
        assert!(flags.contains(ChangeFlags::PAINT));
    }

    // ---- Border and corner radius -----------------------------------------

    /// One paint call, in order.
    #[derive(Debug, PartialEq)]
    enum Op {
        Fill(Point, Size, Color),
        Line(Point, Point, Color),
        Glyphs,
        Clip(Point, Size),
        RoundedClip(Point, Size, f64),
        Pop,
        Path(Point, Rect, usize, f64, Color),
    }

    #[derive(Default)]
    struct OpLog(Vec<Op>);

    impl PaintScene for OpLog {
        fn fill_rect(&mut self, o: Point, s: Size, c: Color) {
            self.0.push(Op::Fill(o, s, c));
        }
        fn draw_text(&mut self, _o: Point, _t: &str) {}
        fn stroke_line(&mut self, p0: Point, p1: Point, _w: f64, c: Color) {
            self.0.push(Op::Line(p0, p1, c));
        }
        fn draw_glyph_run(&mut self, _run: frust::authoring::scene::GlyphRun) {
            self.0.push(Op::Glyphs);
        }
        fn push_clip(&mut self, o: Point, s: Size) {
            self.0.push(Op::Clip(o, s));
        }
        fn push_clip_rounded(&mut self, o: Point, s: Size, r: f64) {
            self.0.push(Op::RoundedClip(o, s, r));
        }
        fn pop_clip(&mut self) {
            self.0.push(Op::Pop);
        }
        fn stroke_path(&mut self, o: Point, path: &kurbo::BezPath, w: f64, brush: &Brush) {
            let Brush::Solid(c) = brush else {
                panic!("a solid stroke")
            };
            let curves = path
                .elements()
                .iter()
                .filter(|e| matches!(e, kurbo::PathEl::CurveTo(..)))
                .count();
            self.0.push(Op::Path(o, path.bounding_box(), curves, w, *c));
        }
    }

    fn ops(rig: &mut Rig) -> Vec<Op> {
        let mut log = OpLog::default();
        rig.root.paint(&mut log, FrameTime::ZERO);
        log.0
    }

    fn framed(
        rows: usize,
        border: bool,
        radius: f64,
    ) -> impl FnMut(&mut App) -> GlyphTableView<App> + 'static {
        move |app: &mut App| {
            let mut view = table(app).border(border).corner_radius(radius);
            view.row_count = rows;
            view
        }
    }

    fn rounded_clips(ops: &[Op]) -> usize {
        ops.iter()
            .filter(|o| matches!(o, Op::RoundedClip(..)))
            .count()
    }

    #[test]
    fn a_default_table_paints_square_and_unframed() {
        let (bg, outline, ..) = resolve_colors(None);
        let size = Size::new(WIDTH, HEIGHT);
        let log = ops(&mut Rig::new(0, table));
        let y = DEFAULT_HEADER_HEIGHT - DIVIDER_WIDTH / 2.0;
        // Ground, three header titles, the header rule, then the body's own.
        assert_eq!(
            log[..5],
            [
                Op::Fill(Point::ORIGIN, size, bg),
                Op::Glyphs,
                Op::Glyphs,
                Op::Glyphs,
                Op::Line(Point::new(0.0, y), Point::new(WIDTH, y), outline),
            ]
        );
        assert!(
            log[5..].iter().all(|o| matches!(o, Op::Clip(..) | Op::Pop)),
            "an empty body draws nothing: {log:?}"
        );

        let rows = ops(&mut Rig::new(20, table));
        assert_eq!(rounded_clips(&rows), 0);
        assert!(!rows.iter().any(|o| matches!(o, Op::Path(..))));
        assert_eq!(
            ops(&mut Rig::new(20, framed(20, false, 0.0))),
            rows,
            "the explicit defaults change nothing"
        );
        for radius in [-4.0, f64::NAN] {
            assert_eq!(ops(&mut Rig::new(20, framed(20, false, radius))), rows);
        }
    }

    #[test]
    fn a_radius_wraps_the_header_and_body_in_one_rounded_clip() {
        let size = Size::new(WIDTH, HEIGHT);
        for rows in [0, 20] {
            let plain = ops(&mut Rig::new(rows, table));
            let mut log = ops(&mut Rig::new(rows, framed(rows, false, 12.0)));
            assert_eq!(rounded_clips(&log), 1);
            assert_eq!(log.remove(0), Op::RoundedClip(Point::ORIGIN, size, 12.0));
            assert_eq!(log.pop(), Some(Op::Pop));
            assert_eq!(log, plain, "everything else paints as before");
        }
        // A radius past half the shorter side is clamped.
        let log = ops(&mut Rig::new(3, framed(3, false, f64::INFINITY)));
        assert_eq!(log[0], Op::RoundedClip(Point::ORIGIN, size, HEIGHT / 2.0));
    }

    #[test]
    fn a_border_strokes_the_outline_over_the_content() {
        let (_, outline, ..) = resolve_colors(None);
        let inset = Rect::new(0.5, 0.5, WIDTH - 0.5, HEIGHT - 0.5);
        let plain = ops(&mut Rig::new(20, table));

        let mut square = ops(&mut Rig::new(20, framed(20, true, 0.0)));
        assert_eq!(
            square.pop(),
            Some(Op::Path(Point::ORIGIN, inset, 0, BORDER_W, outline))
        );
        assert_eq!(square, plain);

        let log = ops(&mut Rig::new(20, framed(20, true, 12.0)));
        assert_eq!(rounded_clips(&log), 1);
        let [.., Op::Pop, Op::Path(o, bounds, curves, width, ink)] = log.as_slice() else {
            panic!("the border follows the clip: {log:?}")
        };
        assert_eq!((*o, *width, *ink), (Point::ORIGIN, BORDER_W, outline));
        // Arc bounds carry rounding error.
        let off = (bounds.x0 - inset.x0)
            .abs()
            .max((bounds.y0 - inset.y0).abs())
            .max((bounds.x1 - inset.x1).abs())
            .max((bounds.y1 - inset.y1).abs());
        assert!(off < 1e-9, "{bounds:?}");
        assert!(*curves >= 4, "four rounded corners");
    }

    #[test]
    fn a_framed_table_still_scrolls_sorts_and_selects() {
        let mut rig = Rig::new(200, framed(200, true, 12.0));
        let name = rect_of(&header(&rig.root.semantics(), 0).1);
        rig.tap(name.center());
        assert_eq!(rig.app.sorts, vec![(0, TableSort::Ascending)]);
        rig.event(&InputEvent::Scroll {
            position: Point::new(100.0, 150.0),
            delta: frust::authoring::ScrollDelta::Pixels(0.0, 400.0),
        });
        rig.frame();
        let update = rig.root.semantics();
        assert_eq!(rect_of(&header(&update, 0).1), name, "the header stays");
        let (row, bounds) = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Row && n.row_index() > Some(0))
            .map(|(_, n)| (n.row_index().unwrap() - 1, rect_of(n)))
            .find(|(_, r)| r.y0 >= 100.0)
            .expect("a scrolled row on screen");
        assert!(row > 5, "the body scrolled");
        rig.tap(bounds.center());
        assert_eq!(rig.app.selects, vec![row]);
    }

    #[test]
    fn the_focus_ring_follows_the_rounded_bottom() {
        let (.., accent, _, _) = resolve_colors(None);
        let ring = |selected: Option<usize>| {
            let mut rig = Rig::new(3, framed(3, false, 12.0));
            rig.event(&InputEvent::Key(KeyEvent {
                key: Key::Named(NamedKey::Tab),
                modifiers: Modifiers::default(),
                repeat: false,
            }));
            rig.app.selected = selected;
            rig.frame();
            let log = ops(&mut rig);
            assert_eq!(rounded_clips(&log), 2, "content, then the ring");
            log.iter()
                .find_map(|o| match o {
                    Op::Path(_, _, curves, _, c) if *c == accent => Some(*curves),
                    _ => None,
                })
                .expect("a focus ring")
        };
        assert!(ring(None) >= 2, "round the body: curved at the bottom");
        assert_eq!(ring(Some(0)), 0, "round an upper row: square");
    }

    #[test]
    fn rebuild_reacts_to_the_border_and_the_radius() {
        let mut counter = 0u64;
        let view = |border: bool, radius: f64| {
            glyph_table(columns(), 3, proc_cell)
                .border(border)
                .corner_radius(radius)
        };
        let a = view(false, 0.0);
        let mut w = View::<App>::build(&a, &mut BuildCtx::new(&mut counter));
        let mut step =
            |prev: &GlyphTableView<App>, next: &GlyphTableView<App>, w: &mut GlyphTableWidget| {
                View::<App>::rebuild(next, prev, w, &mut BuildCtx::new(&mut counter))
            };
        let same = step(&a, &view(false, 0.0), &mut w);
        assert!(!same.contains(ChangeFlags::PAINT));

        let b = view(true, 0.0);
        assert!(step(&a, &b, &mut w).contains(ChangeFlags::PAINT));
        assert!(w.border);
        let c = view(true, 8.0);
        assert!(step(&b, &c, &mut w).contains(ChangeFlags::PAINT));
        assert_eq!(w.corner_radius, 8.0);
        assert!(step(&c, &a, &mut w).contains(ChangeFlags::PAINT));
        assert_eq!((w.border, w.corner_radius), (false, 0.0));
        // A NaN radius is square, and does not repaint every rebuild.
        let nan = view(false, f64::NAN);
        assert!(!step(&nan, &view(false, f64::NAN), &mut w).contains(ChangeFlags::PAINT));
    }
}
