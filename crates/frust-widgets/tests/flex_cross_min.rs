//! Integration tests for cross-axis alignment under a cross minimum
//! (`crates/frust-widgets/src/flex.rs`): `CrossAxisAlignment::Center` centres
//! within the extent the flex finally takes, including when the incoming
//! constraint's cross minimum is larger than the largest child.
//!
//! Child geometry is read back through paint: each leaf fills its own rect, and
//! the recorder captures every `(origin, size)` in child order.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, View, Widget,
};
use frust_widgets::{CrossAxisAlignment, FlexView, column, row};
use kurbo::{Point, Size};
use peniko::Color;

// ---------------------------------------------------------------------------
// Local fixtures: a leaf of fixed intrinsic size with an optional baseline, and
// a recorder that keeps each painted rect.
// ---------------------------------------------------------------------------

struct Leaf {
    intrinsic: Size,
    baseline: Option<f64>,
}

fn leaf(width: f64, height: f64) -> Leaf {
    Leaf {
        intrinsic: Size::new(width, height),
        baseline: None,
    }
}

fn baseline_leaf(width: f64, height: f64, baseline: f64) -> Leaf {
    Leaf {
        intrinsic: Size::new(width, height),
        baseline: Some(baseline),
    }
}

struct LeafWidget {
    intrinsic: Size,
    baseline: Option<f64>,
}

impl View<()> for Leaf {
    type Element = LeafWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> LeafWidget {
        LeafWidget {
            intrinsic: self.intrinsic,
            baseline: self.baseline,
        }
    }

    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut LeafWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.intrinsic = self.intrinsic;
        element.baseline = self.baseline;
        ChangeFlags::LAYOUT
    }
}

impl Widget for LeafWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(self.intrinsic)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        scene.fill_rect(ctx.origin(), ctx.size(), Color::BLACK);
    }

    fn baseline(&self) -> Option<f64> {
        self.baseline
    }
}

#[derive(Default)]
struct Recorder {
    rects: Vec<(Point, Size)>,
}

impl PaintScene for Recorder {
    fn fill_rect(&mut self, origin: Point, size: Size, _color: Color) {
        self.rects.push((origin, size));
    }

    fn draw_text(&mut self, _origin: Point, _text: &str) {}
}

/// Lay `view` out under `bc`, paint it, and return the container size together
/// with each child's `(origin, size)` in child order.
fn lay_out(view: &FlexView<()>, bc: BoxConstraints) -> (Size, Vec<(Point, Size)>) {
    let mut counter = 0u64;
    let mut w = view.build(&mut BuildCtx::new(&mut counter));
    let size = w.layout(&mut LayoutCtx::new(), &bc);
    let mut scene = Recorder::default();
    let mut pctx = PaintCtx::new(Point::ZERO, size);
    w.paint(&mut pctx, &mut scene);
    (size, scene.rects)
}

/// A width of up to 200 and a height of exactly `height`.
fn tight_height(height: f64) -> BoxConstraints {
    BoxConstraints::new(Size::new(0.0, height), Size::new(200.0, height))
}

/// A height of up to 200 and a width of exactly `width`.
fn tight_width(width: f64) -> BoxConstraints {
    BoxConstraints::new(Size::new(width, 0.0), Size::new(width, 200.0))
}

fn origins(rects: &[(Point, Size)]) -> Vec<Point> {
    rects.iter().map(|(origin, _)| *origin).collect()
}

#[test]
fn center_row_centres_a_child_inside_a_tight_height() {
    let view: FlexView<()> = row()
        .cross_axis(CrossAxisAlignment::Center)
        .child(leaf(30.0, 20.0));
    let (size, rects) = lay_out(&view, tight_height(44.0));
    assert_eq!(origins(&rects), [Point::new(0.0, 12.0)]);
    assert_eq!(size, Size::new(30.0, 44.0));
}

#[test]
fn center_column_centres_a_child_inside_a_tight_width() {
    let view: FlexView<()> = column()
        .cross_axis(CrossAxisAlignment::Center)
        .child(leaf(20.0, 30.0));
    let (size, rects) = lay_out(&view, tight_width(44.0));
    assert_eq!(origins(&rects), [Point::new(12.0, 0.0)]);
    assert_eq!(size, Size::new(44.0, 30.0));
}

#[test]
fn children_of_different_heights_are_each_centred_in_the_minimum() {
    let view: FlexView<()> = row()
        .cross_axis(CrossAxisAlignment::Center)
        .child(leaf(30.0, 20.0))
        .child(leaf(30.0, 32.0));
    let (_, rects) = lay_out(&view, tight_height(44.0));
    assert_eq!(
        origins(&rects),
        [Point::new(0.0, 12.0), Point::new(30.0, 6.0)]
    );
}

#[test]
fn center_uses_a_cross_minimum_below_a_looser_maximum() {
    // The returned height is the minimum (44), not the maximum (100).
    let view: FlexView<()> = row()
        .cross_axis(CrossAxisAlignment::Center)
        .child(leaf(30.0, 20.0));
    let bc = BoxConstraints::new(Size::new(0.0, 44.0), Size::new(200.0, 100.0));
    let (size, rects) = lay_out(&view, bc);
    assert_eq!(origins(&rects), [Point::new(0.0, 12.0)]);
    assert_eq!(size.height, 44.0);
}

#[test]
fn center_without_a_cross_minimum_still_shrink_wraps() {
    let view: FlexView<()> = row()
        .cross_axis(CrossAxisAlignment::Center)
        .child(leaf(30.0, 20.0))
        .child(leaf(30.0, 32.0));
    let (size, rects) = lay_out(&view, BoxConstraints::loose(Size::new(200.0, 100.0)));
    assert_eq!(
        origins(&rects),
        [Point::new(0.0, 6.0), Point::new(30.0, 0.0)]
    );
    assert_eq!(size, Size::new(60.0, 32.0));
}

#[test]
fn start_stays_at_the_cross_start_under_a_tight_height() {
    let view: FlexView<()> = row()
        .cross_axis(CrossAxisAlignment::Start)
        .child(leaf(30.0, 20.0));
    let (_, rects) = lay_out(&view, tight_height(44.0));
    assert_eq!(origins(&rects), [Point::new(0.0, 0.0)]);
}

#[test]
fn baseline_row_keeps_top_packing_under_a_tight_height() {
    // Baselines 16 and 24: the first child drops by 8 to meet the second, and
    // the spare height of the 44 extent stays below both.
    let view: FlexView<()> = row()
        .cross_axis(CrossAxisAlignment::Baseline)
        .child(baseline_leaf(30.0, 20.0, 16.0))
        .child(baseline_leaf(30.0, 30.0, 24.0))
        .child(leaf(30.0, 10.0));
    let (size, rects) = lay_out(&view, tight_height(44.0));
    assert_eq!(
        origins(&rects),
        [
            Point::new(0.0, 8.0),
            Point::new(30.0, 0.0),
            Point::new(60.0, 0.0)
        ]
    );
    assert_eq!(size.height, 44.0);
}
