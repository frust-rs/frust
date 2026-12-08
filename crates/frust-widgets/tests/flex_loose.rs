//! Integration tests for `FlexChild::loose`
//! (`crates/frust-widgets/src/flex.rs`): a loose flexible child is laid out
//! under a main constraint of `0..=share` instead of the tight `share..=share`,
//! so a child with a smaller natural size keeps that size and leaves the rest
//! of the row to its neighbours (Flutter's `FlexFit.loose`).
//!
//! Child geometry is read back through paint: each leaf fills its own rect, and
//! the recorder captures every `(origin, size)` in child order.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, LayoutCtx, PaintCtx, PaintScene, View, Widget,
};
use frust_widgets::{FlexView, MainAxisAlignment, column, flexible, inflexible, row};
use kurbo::{Point, Size};
use peniko::Color;

// ---------------------------------------------------------------------------
// Local fixtures: a leaf of fixed intrinsic size whose rebuild reports no
// change when its size is unchanged (so layout-flag assertions are exact), and
// a recorder that keeps each painted rect.
// ---------------------------------------------------------------------------

struct Leaf {
    intrinsic: Size,
}

fn leaf(width: f64, height: f64) -> Leaf {
    Leaf {
        intrinsic: Size::new(width, height),
    }
}

struct LeafWidget {
    intrinsic: Size,
}

impl View<()> for Leaf {
    type Element = LeafWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> LeafWidget {
        LeafWidget {
            intrinsic: self.intrinsic,
        }
    }

    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut LeafWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        if element.intrinsic == self.intrinsic {
            return ChangeFlags::NONE;
        }
        element.intrinsic = self.intrinsic;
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

/// Lay `view` out under a loose `bound`, paint it, and return the container
/// size together with each child's `(origin, size)` in child order.
fn lay_out(view: &FlexView<()>, bound: Size) -> (Size, Vec<(Point, Size)>) {
    let mut counter = 0u64;
    let mut w = view.build(&mut BuildCtx::new(&mut counter));
    let size = w.layout(&mut LayoutCtx::new(), &BoxConstraints::loose(bound));
    let mut scene = Recorder::default();
    let mut pctx = PaintCtx::new(Point::ZERO, size);
    w.paint(&mut pctx, &mut scene);
    (size, scene.rects)
}

// ---------------------------------------------------------------------------
// Row: loose flexible child beside an inflexible one.
// ---------------------------------------------------------------------------

#[test]
fn loose_child_keeps_natural_width_and_neighbour_sits_after_it() {
    // [loose 'ab' (30px natural)][inflexible 50px] in a 200px row. The loose
    // child takes its natural 30px, not its 150px share, and the 50px child
    // starts directly after it.
    let view: FlexView<()> = row()
        .push(flexible(1, leaf(30.0, 10.0)).loose())
        .child(leaf(50.0, 10.0));
    let (size, rects) = lay_out(&view, Size::new(200.0, 100.0));
    assert_eq!(rects[0], (Point::new(0.0, 0.0), Size::new(30.0, 10.0)));
    assert_eq!(rects[1], (Point::new(30.0, 0.0), Size::new(50.0, 10.0)));
    // Flexible children present on a bounded axis: the container still fills it.
    assert_eq!(size.width, 200.0);
}

#[test]
fn main_axis_end_does_not_move_a_loose_child() {
    // Main-axis `End` is a no-op once any child is flexible, loose or tight.
    // The loose 30px child stays at the start and the unused space trails it;
    // the row still fills its 200px bound.
    let view: FlexView<()> = row()
        .main_axis(MainAxisAlignment::End)
        .push(flexible(1, leaf(30.0, 10.0)).loose());
    let (size, rects) = lay_out(&view, Size::new(200.0, 100.0));
    assert_eq!(rects[0], (Point::new(0.0, 0.0), Size::new(30.0, 10.0)));
    assert_eq!(size.width, 200.0);
}

#[test]
fn loose_child_with_long_name_is_bounded_by_its_share() {
    // A 500px name in the same row is capped at the free space left by the
    // 50px neighbour: 200 - 50 = 150px.
    let view: FlexView<()> = row()
        .push(flexible(1, leaf(500.0, 10.0)).loose())
        .child(leaf(50.0, 10.0));
    let (_, rects) = lay_out(&view, Size::new(200.0, 100.0));
    assert_eq!(rects[0], (Point::new(0.0, 0.0), Size::new(150.0, 10.0)));
    assert_eq!(rects[1], (Point::new(150.0, 0.0), Size::new(50.0, 10.0)));
}

#[test]
fn tight_flexible_child_still_fills_its_share() {
    // Without `.loose()` the 30px child is forced to its full 150px share, so
    // the neighbour lands at the share's end, as before this change.
    let view: FlexView<()> = row().flex(1, leaf(30.0, 10.0)).child(leaf(50.0, 10.0));
    let (_, rects) = lay_out(&view, Size::new(200.0, 100.0));
    assert_eq!(rects[0], (Point::new(0.0, 0.0), Size::new(150.0, 10.0)));
    assert_eq!(rects[1], (Point::new(150.0, 0.0), Size::new(50.0, 10.0)));
}

#[test]
fn loose_on_inflexible_child_is_a_no_op() {
    // `.loose()` has no effect on an inflexible child: it still sizes to its
    // natural width, and the flexible sibling takes the remaining 170px.
    let view: FlexView<()> = row()
        .push(inflexible(leaf(30.0, 10.0)).loose())
        .flex(1, leaf(1000.0, 10.0));
    let (_, rects) = lay_out(&view, Size::new(200.0, 100.0));
    assert_eq!(rects[0], (Point::new(0.0, 0.0), Size::new(30.0, 10.0)));
    assert_eq!(rects[1], (Point::new(30.0, 0.0), Size::new(170.0, 10.0)));
}

#[test]
fn two_loose_children_share_by_flex_factor_as_upper_bounds() {
    // Free space 200 split 1:3 gives shares 50 and 150. Each loose child is
    // capped at its share, so the 1000px child is clipped to 50 and the 10px
    // child keeps its 10px natural size.
    let view: FlexView<()> = row()
        .push(flexible(1, leaf(1000.0, 10.0)).loose())
        .push(flexible(3, leaf(10.0, 10.0)).loose());
    let (size, rects) = lay_out(&view, Size::new(200.0, 100.0));
    assert_eq!(rects[0], (Point::new(0.0, 0.0), Size::new(50.0, 10.0)));
    assert_eq!(rects[1], (Point::new(50.0, 0.0), Size::new(10.0, 10.0)));
    assert_eq!(size.width, 200.0);
}

#[test]
fn loose_column_lays_out_along_the_vertical_axis() {
    // Column: a loose flexible 30px-tall child then a 50px inflexible child in
    // a 300px column. The loose child keeps 30px; the second starts at y = 30.
    let view: FlexView<()> = column()
        .push(flexible(1, leaf(10.0, 30.0)).loose())
        .child(leaf(10.0, 50.0));
    let (size, rects) = lay_out(&view, Size::new(100.0, 300.0));
    assert_eq!(rects[0], (Point::new(0.0, 0.0), Size::new(10.0, 30.0)));
    assert_eq!(rects[1], (Point::new(0.0, 30.0), Size::new(10.0, 50.0)));
    assert_eq!(size.height, 300.0);
}

// ---------------------------------------------------------------------------
// Rebuild: switching the fit flag relayouts.
// ---------------------------------------------------------------------------

#[test]
fn toggling_loose_relayouts_and_changes_the_geometry() {
    let mut counter = 0u64;
    let tight: FlexView<()> = row().flex(1, leaf(30.0, 10.0));
    let mut w = tight.build(&mut BuildCtx::new(&mut counter));
    let tight_size = w.layout(
        &mut LayoutCtx::new(),
        &BoxConstraints::loose(Size::new(200.0, 100.0)),
    );
    assert_eq!(tight_size.width, 200.0);

    let loose: FlexView<()> = row().push(flexible(1, leaf(30.0, 10.0)).loose());
    let flags = loose.rebuild(&tight, &mut w, &mut BuildCtx::new(&mut counter));
    assert!(flags.needs_layout(), "switching to loose must relayout");
    let loose_size = w.layout(
        &mut LayoutCtx::new(),
        &BoxConstraints::loose(Size::new(200.0, 100.0)),
    );
    // The container still fills the bound (flexible child present), but the
    // child now keeps its natural 30px.
    assert_eq!(loose_size.width, 200.0);

    let same = row().push(flexible(1, leaf(30.0, 10.0)).loose());
    assert!(
        !same
            .rebuild(&loose, &mut w, &mut BuildCtx::new(&mut counter))
            .needs_layout(),
        "an unchanged fit flag must not relayout"
    );

    let back = row().flex(1, leaf(30.0, 10.0));
    assert!(
        back.rebuild(&same, &mut w, &mut BuildCtx::new(&mut counter))
            .needs_layout(),
        "switching back to tight must relayout"
    );
}
