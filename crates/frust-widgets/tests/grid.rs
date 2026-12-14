//! Integration tests for `grid` (`crates/frust-widgets/src/grid.rs`).

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, View, Widget,
};
use frust_widgets::{GridView, grid};
use kurbo::{Point, Size};
use peniko::Color;

/// A leaf with a fixed height that takes whatever width it is given (its own
/// width when unconstrained); the size doubles as an identity handle.
struct Leaf(Size);

struct LeafWidget(Size);

fn leaf(w: f64, h: f64) -> Leaf {
    Leaf(Size::new(w, h))
}

impl View<()> for Leaf {
    type Element = LeafWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> LeafWidget {
        LeafWidget(self.0)
    }

    fn rebuild(&self, _prev: &Self, _el: &mut LeafWidget, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for LeafWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        // Fill a tight width; otherwise keep the natural size.
        bc.constrain(self.0)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        scene.fill_rect(ctx.origin(), ctx.size(), Color::BLACK);
    }
}

#[derive(Default)]
struct Rects(Vec<(Point, Size)>);

impl PaintScene for Rects {
    fn fill_rect(&mut self, origin: Point, size: Size, _color: Color) {
        self.0.push((origin, size));
    }
    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

fn run(view: &GridView<()>, bc: BoxConstraints) -> (Size, Vec<(Point, Size)>) {
    let mut counter = 0u64;
    let mut w = view.build(&mut BuildCtx::new(&mut counter));
    let size = w.layout(&mut LayoutCtx::new(), &bc);
    let mut rec = Rects::default();
    w.paint(&mut PaintCtx::new(Point::ZERO, size), &mut rec);
    (size, rec.0)
}

fn loose(w: f64, h: f64) -> BoxConstraints {
    BoxConstraints::loose(Size::new(w, h))
}

fn origins(rects: &[(Point, Size)]) -> Vec<(f64, f64)> {
    rects.iter().map(|(p, _)| (p.x, p.y)).collect()
}

fn n_leaves(view: GridView<()>, n: usize, h: f64) -> GridView<()> {
    (0..n).fold(view, |v, _| v.child(leaf(10.0, h)))
}

#[test]
fn two_columns_at_600() {
    let v = n_leaves(grid().min_column_width(290.0).gap(16.0), 2, 10.0);
    let (size, r) = run(&v, loose(600.0, 1000.0));
    assert_eq!(r[0].1.width, 292.0);
    assert_eq!(r[1].1.width, 292.0);
    assert_eq!(origins(&r), vec![(0.0, 0.0), (308.0, 0.0)]);
    assert_eq!(size, Size::new(600.0, 10.0));
}

#[test]
fn one_column_at_289() {
    let v = n_leaves(grid().min_column_width(290.0).gap(16.0), 2, 10.0);
    let (_, r) = run(&v, loose(289.0, 1000.0));
    assert_eq!(r[0].1.width, 289.0);
    assert_eq!(origins(&r), vec![(0.0, 0.0), (0.0, 26.0)]);
}

#[test]
fn underfull_last_row_keeps_column_width() {
    let v = n_leaves(grid().min_column_width(290.0).gap(16.0), 5, 10.0);
    let (size, r) = run(&v, loose(600.0, 1000.0));
    assert_eq!(r.len(), 5);
    assert_eq!(r[4].0, Point::new(0.0, 52.0));
    assert!(r.iter().all(|c| c.1.width == 292.0));
    assert_eq!(size.height, 10.0 * 3.0 + 16.0 * 2.0);
}

#[test]
fn max_columns_caps() {
    let v = n_leaves(grid().min_column_width(100.0).max_columns(2), 4, 10.0);
    let (_, r) = run(&v, loose(1000.0, 1000.0));
    assert_eq!(r[0].1.width, 500.0);
    assert_eq!(origins(&r)[2], (0.0, 10.0));
}

#[test]
fn zero_min_width_is_one_column_per_child() {
    let v = n_leaves(grid(), 4, 10.0);
    let (_, r) = run(&v, loose(400.0, 100.0));
    assert_eq!(r[0].1.width, 100.0);
    assert_eq!(origins(&r)[3], (300.0, 0.0));
}

#[test]
fn row_height_and_stretch() {
    let mk = |stretch| {
        grid::<()>()
            .min_column_width(100.0)
            .stretch_rows(stretch)
            .child(leaf(10.0, 10.0))
            .child(leaf(10.0, 30.0))
            .child(leaf(10.0, 5.0))
    };
    let (size, r) = run(&mk(false), loose(200.0, 1000.0));
    assert_eq!(r[0].1.height, 10.0);
    assert_eq!(r[1].1.height, 30.0);
    assert_eq!(r[2].0.y, 30.0);
    assert_eq!(size.height, 35.0);
    let (_, r) = run(&mk(true), loose(200.0, 1000.0));
    assert_eq!(r[0].1.height, 30.0);
    assert_eq!(r[1].1.height, 30.0);
    assert_eq!(r[2].1.height, 5.0);
}

#[test]
fn unbounded_width_is_one_row() {
    let bc = BoxConstraints::new(Size::ZERO, Size::new(f64::INFINITY, 100.0));
    let v = n_leaves(grid().gap(5.0), 3, 10.0);
    let (size, r) = run(&v, bc);
    assert_eq!(origins(&r), vec![(0.0, 0.0), (15.0, 0.0), (30.0, 0.0)]);
    assert_eq!(size, Size::new(40.0, 10.0));
    let v = n_leaves(grid().min_column_width(50.0), 2, 10.0);
    let (size, r) = run(&v, bc);
    assert_eq!(r[1].0.x, 50.0);
    assert_eq!(size.width, 100.0);
}

#[test]
fn unbounded_width_honours_max_columns_and_equal_columns() {
    let bc = BoxConstraints::new(Size::ZERO, Size::new(f64::INFINITY, 100.0));
    // Four children capped at two columns wrap into two rows.
    let v = n_leaves(grid().max_columns(2).gap(5.0), 4, 10.0);
    let (size, r) = run(&v, bc);
    assert_eq!(
        origins(&r),
        vec![(0.0, 0.0), (15.0, 0.0), (0.0, 15.0), (15.0, 15.0)]
    );
    assert_eq!(size, Size::new(25.0, 25.0));
    // With no minimum width every column takes the widest child's width.
    let v: GridView<()> = grid().child(leaf(10.0, 5.0)).child(leaf(30.0, 5.0));
    let (size, r) = run(&v, bc);
    assert_eq!(r[0].1.width, 30.0);
    assert_eq!(r[1].0.x, 30.0);
    assert_eq!(size, Size::new(60.0, 5.0));
}

#[test]
fn empty_grid_has_no_height() {
    let v: GridView<()> = grid().min_column_width(50.0).gap(8.0);
    let (size, r) = run(&v, loose(200.0, 100.0));
    assert!(r.is_empty());
    assert_eq!(size.height, 0.0);
    let bc = BoxConstraints::new(Size::ZERO, Size::new(f64::INFINITY, 100.0));
    let (size, _) = run(&v, bc);
    assert_eq!(size, Size::ZERO);
}

#[test]
fn keyed_reorder_preserves_child_state() {
    let mut counter = 0u64;
    let before: GridView<()> = grid().keyed(1, leaf(10.0, 5.0)).keyed(2, leaf(10.0, 7.0));
    let mut w = before.build(&mut BuildCtx::new(&mut counter));
    let after: GridView<()> = grid().keyed(2, leaf(10.0, 7.0)).keyed(1, leaf(10.0, 5.0));
    after.rebuild(&before, &mut w, &mut BuildCtx::new(&mut counter));
    let size = w.layout(&mut LayoutCtx::new(), &loose(100.0, 100.0));
    let mut rec = Rects::default();
    w.paint(&mut PaintCtx::new(Point::ZERO, size), &mut rec);
    let heights: Vec<f64> = rec.0.iter().map(|r| r.1.height).collect();
    assert_eq!(heights, vec![7.0, 5.0]);
}

#[test]
fn bad_gaps_act_as_zero() {
    for bad in [-5.0, f64::NAN, f64::INFINITY] {
        let v = n_leaves(grid().min_column_width(50.0).gap(bad), 2, 10.0);
        let (_, r) = run(&v, loose(100.0, 100.0));
        assert_eq!(origins(&r), vec![(0.0, 0.0), (50.0, 0.0)]);
    }
}

#[test]
fn changed_builder_value_sets_layout() {
    let mut counter = 0u64;
    let a: GridView<()> = grid().min_column_width(100.0);
    let mut w = a.build(&mut BuildCtx::new(&mut counter));
    let same = grid::<()>().min_column_width(100.0);
    let f = same.rebuild(&a, &mut w, &mut BuildCtx::new(&mut counter));
    assert!(!f.contains(ChangeFlags::LAYOUT));
    let b = grid::<()>().min_column_width(120.0);
    let f = b.rebuild(&a, &mut w, &mut BuildCtx::new(&mut counter));
    assert!(f.contains(ChangeFlags::LAYOUT));
}

#[test]
fn visits_children_in_order() {
    let mut counter = 0u64;
    let w = n_leaves(grid(), 3, 10.0).build(&mut BuildCtx::new(&mut counter));
    let mut n = 0;
    w.visit_children(&mut |_| n += 1);
    assert_eq!(n, 3);
    assert!(!w.hit_test_self());
}
