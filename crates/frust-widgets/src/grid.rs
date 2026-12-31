//! Non-scrolling grid container: equal-width columns chosen from a minimum
//! column width.
//!
//! [`GridView`]/[`GridWidget`] are the declarative/retained pair (mirroring
//! [`crate::wrap`]). Unlike `wrap`, which leaves every child at its natural
//! width, the grid gives every child the same column width, so the last row of
//! a card grid lines up with the rows above it. The column count is
//! `floor((W + column_gap) / (min_column_width + column_gap))` (at least one,
//! at most `max_columns`) and is never reduced to the child count, so an
//! underfull last row keeps empty cells. Under an unbounded width (an
//! inflexible child of a `row()`, a horizontal scroll) there is no width to
//! divide: the columns are `min_column_width` wide (or as wide as the widest
//! child when that is 0), and there are `max_columns` of them (every child in
//! one row when unset). For a lazy, scrolling grid use `sliver_grid` instead.
//!
//! ```
//! use frust_widgets::{GridView, grid, text};
//! # fn demo() -> GridView<()> {
//! grid()
//!     .min_column_width(290.0)
//!     .gap(16.0)
//!     .child(text("one"))
//!     .child(text("two"))
//! # }
//! # let _ = demo();
//! ```

use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, SemanticsCtx, View, ViewSeq, Widget, any,
};
use kurbo::{Point, Rect, Size};

use crate::ChildKey;

/// Keep a width or gap only when it is finite and positive.
fn sanitize(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

struct GridChild<State: 'static> {
    view: AnyView<State>,
    key: Option<ChildKey>,
}

/// A declarative non-scrolling grid. See the [module docs](self).
pub struct GridView<State: 'static> {
    min_column_width: f64,
    max_columns: Option<usize>,
    column_gap: f64,
    row_gap: f64,
    stretch_rows: bool,
    children: Vec<GridChild<State>>,
}

/// An empty grid, ready for fluent children.
pub fn grid<State: 'static>() -> GridView<State> {
    GridView {
        min_column_width: 0.0,
        max_columns: None,
        column_gap: 0.0,
        row_gap: 0.0,
        stretch_rows: false,
        children: Vec::new(),
    }
}

impl<State: 'static> GridView<State> {
    /// Append a child. Accepts any [`View`]; erasure happens internally.
    pub fn child<V: View<State>>(mut self, view: V) -> Self {
        self.children.push(GridChild {
            view: any(view),
            key: None,
        });
        self
    }

    /// Append a child tagged with a stable [`ChildKey`], so its state survives a
    /// reorder. It may sit beside unkeyed children, which are matched by their
    /// order among themselves (see [`crate::keyed`]).
    pub fn keyed<V: View<State>>(mut self, key: impl Into<ChildKey>, view: V) -> Self {
        self.children.push(GridChild {
            view: any(view),
            key: Some(key.into()),
        });
        self
    }

    /// Append every element of `children` (any [`ViewSeq`]) as an unkeyed child.
    pub fn children<M>(mut self, children: impl ViewSeq<State, M>) -> Self {
        let mut erased = Vec::new();
        children.extend_views(&mut erased);
        self.children
            .extend(erased.into_iter().map(|view| GridChild { view, key: None }));
        self
    }

    /// Apply `f` to the builder only when `cond` is true.
    pub fn when(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond { f(self) } else { self }
    }

    /// Apply `f` with the contained value when `opt` is `Some`.
    pub fn when_some<T>(self, opt: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match opt {
            Some(value) => f(self, value),
            None => self,
        }
    }

    /// Set the minimum column width. `0` (the default) means one column per
    /// child, up to [`max_columns`](Self::max_columns). A negative, NaN or
    /// infinite value is treated as `0`.
    pub fn min_column_width(mut self, width: f64) -> Self {
        self.min_column_width = sanitize(width);
        self
    }

    /// Cap the number of columns.
    pub fn max_columns(mut self, max_columns: usize) -> Self {
        self.max_columns = Some(max_columns);
        self
    }

    /// Set both the column and the row gap. A negative, NaN or infinite value
    /// is treated as `0`.
    pub fn gap(mut self, gap: f64) -> Self {
        self.column_gap = sanitize(gap);
        self.row_gap = self.column_gap;
        self
    }

    /// Set the space between columns. A negative, NaN or infinite value is
    /// treated as `0`.
    pub fn column_gap(mut self, gap: f64) -> Self {
        self.column_gap = sanitize(gap);
        self
    }

    /// Set the space between rows. A negative, NaN or infinite value is
    /// treated as `0`.
    pub fn row_gap(mut self, gap: f64) -> Self {
        self.row_gap = sanitize(gap);
        self
    }

    /// When true every child in a row is given the row's height; when false
    /// (the default) each child keeps its own height, placed at the top of its
    /// row.
    pub fn stretch_rows(mut self, stretch: bool) -> Self {
        self.stretch_rows = stretch;
        self
    }
}

/// The retained widget for a [`GridView`].
pub struct GridWidget {
    min_column_width: f64,
    max_columns: Option<usize>,
    column_gap: f64,
    row_gap: f64,
    stretch_rows: bool,
    children: Vec<ChildPod>,
}

impl<State: 'static> View<State> for GridView<State> {
    type Element = GridWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> GridWidget {
        let children = self
            .children
            .iter()
            .map(|child| crate::authoring::build_child(&child.view, ctx))
            .collect();
        GridWidget {
            min_column_width: self.min_column_width,
            max_columns: self.max_columns,
            column_gap: self.column_gap,
            row_gap: self.row_gap,
            stretch_rows: self.stretch_rows,
            children,
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut GridWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        let mut flags = ChangeFlags::NONE;
        if prev.min_column_width != self.min_column_width
            || prev.max_columns != self.max_columns
            || prev.column_gap != self.column_gap
            || prev.row_gap != self.row_gap
            || prev.stretch_rows != self.stretch_rows
        {
            element.min_column_width = self.min_column_width;
            element.max_columns = self.max_columns;
            element.column_gap = self.column_gap;
            element.row_gap = self.row_gap;
            element.stretch_rows = self.stretch_rows;
            flags |= ChangeFlags::LAYOUT;
        }
        flags |= crate::authoring::rebuild_children(
            &prev.children,
            &self.children,
            &mut element.children,
            ctx,
            |child| &child.view,
            |child| child.key,
        );
        flags
    }

    fn teardown(&self, element: &mut GridWidget, ctx: &mut BuildCtx<'_>) {
        for (child, pod) in self.children.iter().zip(element.children.iter_mut()) {
            crate::authoring::teardown_child(&child.view, pod, ctx);
        }
    }
}

impl GridWidget {
    /// Unbounded width (for example an inflexible child of a `row()`): the
    /// same equal-column rule with no width to divide. The column width is
    /// `min_column_width`, or the widest child's natural width when that is 0;
    /// the column count is `max_columns` (or one row of every child when
    /// unset), never more than the child count.
    fn layout_unbounded(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let count = self.children.len();
        let max_h = bc.max().height;
        let col_w = if self.min_column_width > 0.0 {
            self.min_column_width
        } else {
            let loose = BoxConstraints::new(Size::ZERO, Size::new(f64::INFINITY, max_h));
            self.children
                .iter_mut()
                .map(|pod| pod.layout_child(ctx, &loose).width)
                .fold(0.0, f64::max)
        };
        let cols = self
            .max_columns
            .map_or(count, |cap| cap.max(1))
            .min(count)
            .max(1);
        let height = self.place_rows(ctx, cols, col_w, max_h);
        let width = if count == 0 {
            0.0
        } else {
            cols as f64 * col_w + (cols - 1) as f64 * self.column_gap
        };
        bc.constrain(Size::new(width, height))
    }

    /// Lay the children out row by row in `cols` columns of `col_w`, each
    /// child tight to the column width and loose in height; returns the total
    /// height (rows plus row gaps).
    fn place_rows(&mut self, ctx: &mut LayoutCtx, cols: usize, col_w: f64, max_h: f64) -> f64 {
        let gap = self.column_gap;
        let child_bc = BoxConstraints::new(Size::new(col_w, 0.0), Size::new(col_w, max_h));
        let count = self.children.len();
        let mut y = 0.0;
        let mut start = 0;
        while start < count {
            let end = (start + cols).min(count);
            let sizes: Vec<Size> = self.children[start..end]
                .iter_mut()
                .map(|pod| pod.layout_child(ctx, &child_bc))
                .collect();
            let row_h = sizes.iter().map(|s| s.height).fold(0.0, f64::max);
            for (col, (pod, size)) in self.children[start..end].iter_mut().zip(&sizes).enumerate() {
                if self.stretch_rows && size.height != row_h {
                    let tight = BoxConstraints::tight(Size::new(col_w, row_h));
                    pod.layout_child(ctx, &tight);
                }
                pod.set_origin(Point::new(col as f64 * (col_w + gap), y));
            }
            y += row_h;
            start = end;
            if start < count {
                y += self.row_gap;
            }
        }
        y
    }
}

impl Widget for GridWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let width = bc.max().width;
        if !width.is_finite() {
            return self.layout_unbounded(ctx, bc);
        }
        let gap = self.column_gap;
        let mut cols = if self.min_column_width > 0.0 {
            ((width + gap) / (self.min_column_width + gap))
                .floor()
                .max(1.0) as usize
        } else {
            self.children.len().max(1)
        };
        if let Some(cap) = self.max_columns {
            cols = cols.min(cap.max(1));
        }
        let col_w = ((width - (cols - 1) as f64 * gap) / cols as f64).max(0.0);
        let y = self.place_rows(ctx, cols, col_w, bc.max().height);
        bc.constrain(Size::new(width, y))
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        // Paint-time culling against the visible rect a scroll ancestor threads
        // (one viewport of warm margin each side). Focused children and any
        // child during a hero transition are exempt, as in `WrapWidget`.
        let cull = ctx
            .visible_rect()
            .map(|vr| vr.inflate(vr.width(), vr.height()));
        let hero_in_flight = ctx.hero_active();
        for pod in &mut self.children {
            if let Some(warm) = cull {
                let exempt = hero_in_flight || pod.is_focused();
                if !exempt {
                    let child_abs =
                        Rect::from_origin_size(ctx.origin() + pod.origin().to_vec2(), pod.size());
                    if !child_abs.overlaps(warm) {
                        continue;
                    }
                }
            }
            pod.paint_child(ctx, scene);
        }
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        crate::authoring::route_event(&mut self.children, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        for pod in &self.children {
            pod.semantics_child(ctx);
        }
    }

    // Lays out its children and paints nothing of its own.
    fn hit_test_self(&self) -> bool {
        false
    }

    crate::authoring::visit_children!(children);
}
