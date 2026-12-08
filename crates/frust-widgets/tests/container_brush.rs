//! Integration tests for [`ContainerView::fill_brush`]
//! (`crates/frust-widgets/src/container.rs`): a non-solid brush paints through
//! the scene's brush fill with the box's rounded-corner radius, gradient
//! positions are translated from the box's local space into scene space,
//! solid `fill(Color)` keeps its exact per-corner command, the later of
//! `fill`/`fill_brush` wins, and a brush change is a paint-only rebuild.

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, CornerRadii, LayoutCtx, PaintCtx, PaintScene, View,
    Widget,
};
use frust_widgets::{colored_box, container};
use kurbo::{Point, Size};
use peniko::{
    Blob, Brush, Color, Gradient, GradientKind, ImageAlphaType, ImageBrush, ImageData, ImageFormat,
};

#[derive(Debug, PartialEq)]
enum Fill {
    /// The solid per-corner call (`fill(Color)`'s path).
    Solid { radii: CornerRadii, color: Color },
    /// The brush call (`fill_brush`'s path): uniform radius, brush as given.
    Brush {
        origin: Point,
        size: Size,
        radius: f64,
        brush: Brush,
    },
}

#[derive(Default)]
struct Recorder {
    fills: Vec<Fill>,
}

impl PaintScene for Recorder {
    fn fill_rect(&mut self, _origin: Point, _size: Size, _color: Color) {}
    fn draw_text(&mut self, _origin: Point, _text: &str) {}

    fn fill_rounded_rect_radii(
        &mut self,
        _origin: Point,
        _size: Size,
        radii: CornerRadii,
        color: Color,
    ) {
        self.fills.push(Fill::Solid { radii, color });
    }

    fn fill_rounded_rect_brush(&mut self, origin: Point, size: Size, radius: f64, brush: &Brush) {
        self.fills.push(Fill::Brush {
            origin,
            size,
            radius,
            brush: brush.clone(),
        });
    }
}

fn build<S: 'static, V: View<S>>(view: &V) -> V::Element {
    let mut counter = 0u64;
    view.build(&mut BuildCtx::new(&mut counter))
}

fn paint_at(w: &mut impl Widget, origin: Point, size: Size) -> Recorder {
    let mut rec = Recorder::default();
    let mut ctx = PaintCtx::new(origin, size);
    w.paint(&mut ctx, &mut rec);
    rec
}

fn layout_at(w: &mut impl Widget, size: Size) -> Size {
    let mut lctx = LayoutCtx::new();
    w.layout(&mut lctx, &BoxConstraints::tight(size))
}

fn linear_gradient() -> Gradient {
    Gradient::new_linear((0.0, 0.0), (0.0, 100.0)).with_stops([Color::WHITE, Color::BLACK])
}

#[test]
fn fill_brush_linear_gradient_records_a_brush_fill_with_the_box_rect_and_radius() {
    let view: frust_widgets::ContainerView<()> = colored_box()
        .fill_brush(linear_gradient())
        .radius(6.0)
        .expand();
    let mut w = build(&view);
    let size = layout_at(&mut w, Size::new(200.0, 100.0));
    let rec = paint_at(&mut w, Point::ZERO, size);

    assert_eq!(rec.fills.len(), 1, "one brush fill, nothing else");
    let Fill::Brush {
        origin,
        size,
        radius,
        brush,
    } = &rec.fills[0]
    else {
        panic!(
            "a gradient must take the brush path, got {:?}",
            rec.fills[0]
        );
    };
    assert_eq!(*origin, Point::ZERO);
    assert_eq!(*size, Size::new(200.0, 100.0));
    assert_eq!(*radius, 6.0);
    let Brush::Gradient(g) = brush else {
        panic!("expected a gradient brush, got {brush:?}");
    };
    assert_eq!(g, &linear_gradient());
}

#[test]
fn fill_brush_translates_gradient_positions_from_local_into_scene_space() {
    let view: frust_widgets::ContainerView<()> =
        colored_box().fill_brush(linear_gradient()).expand();
    let mut w = build(&view);
    let size = layout_at(&mut w, Size::new(200.0, 100.0));
    let rec = paint_at(&mut w, Point::new(10.0, 20.0), size);

    let Fill::Brush { brush, .. } = &rec.fills[0] else {
        panic!("expected a brush fill, got {:?}", rec.fills[0]);
    };
    let Brush::Gradient(g) = brush else {
        panic!("expected a gradient brush, got {brush:?}");
    };
    let GradientKind::Linear(pos) = &g.kind else {
        panic!("expected a linear gradient, got {:?}", g.kind);
    };
    assert_eq!(
        pos.start,
        Point::new(10.0, 20.0),
        "local (0,0) maps to the box origin"
    );
    assert_eq!(
        pos.end,
        Point::new(10.0, 120.0),
        "local (0,100) maps to origin + (0,100)"
    );
}

#[test]
fn fill_color_still_records_the_same_solid_command() {
    let view: frust_widgets::ContainerView<()> =
        colored_box().fill(Color::WHITE).radius(8.0).expand();
    let mut w = build(&view);
    let size = layout_at(&mut w, Size::new(100.0, 50.0));
    let rec = paint_at(&mut w, Point::ZERO, size);

    assert_eq!(
        rec.fills,
        vec![Fill::Solid {
            radii: CornerRadii::new(8.0, 8.0, 8.0, 8.0),
            color: Color::WHITE,
        }],
        "a solid fill keeps the exact per-corner solid call, never the brush call"
    );
}

#[test]
fn fill_then_fill_brush_the_brush_wins() {
    let view: frust_widgets::ContainerView<()> = colored_box()
        .fill(Color::WHITE)
        .fill_brush(linear_gradient())
        .expand();
    let mut w = build(&view);
    let size = layout_at(&mut w, Size::new(100.0, 50.0));
    let rec = paint_at(&mut w, Point::ZERO, size);

    assert_eq!(rec.fills.len(), 1);
    assert!(
        matches!(
            &rec.fills[0],
            Fill::Brush {
                brush: Brush::Gradient(_),
                ..
            }
        ),
        "the later fill_brush wins, got {:?}",
        rec.fills[0]
    );
}

#[test]
fn fill_brush_then_fill_the_solid_wins() {
    let view: frust_widgets::ContainerView<()> = colored_box()
        .fill_brush(linear_gradient())
        .fill(Color::BLACK)
        .expand();
    let mut w = build(&view);
    let size = layout_at(&mut w, Size::new(100.0, 50.0));
    let rec = paint_at(&mut w, Point::ZERO, size);

    assert_eq!(rec.fills.len(), 1);
    assert!(
        matches!(&rec.fills[0], Fill::Solid { color, .. } if *color == Color::BLACK),
        "the later fill wins, got {:?}",
        rec.fills[0]
    );
}

#[test]
fn changing_only_the_brush_repaints_but_does_not_relayout() {
    let before: frust_widgets::ContainerView<()> =
        container(colored_box::<()>().expand()).fill_brush(linear_gradient());
    let mut w = build(&before);
    let after: frust_widgets::ContainerView<()> = container(colored_box::<()>().expand())
        .fill_brush(
            Gradient::new_radial((50.0, 50.0), 40.0).with_stops([Color::WHITE, Color::BLACK]),
        );
    let mut counter = 0u64;
    let flags = after.rebuild(&before, &mut w, &mut BuildCtx::new(&mut counter));
    assert!(
        flags.contains(ChangeFlags::PAINT),
        "a brush change marks paint"
    );
    assert!(
        !flags.contains(ChangeFlags::LAYOUT),
        "a brush change never marks layout"
    );
}

#[test]
fn unchanged_brush_marks_nothing() {
    let before: frust_widgets::ContainerView<()> =
        container(colored_box::<()>().expand()).fill_brush(linear_gradient());
    let mut w = build(&before);
    let same: frust_widgets::ContainerView<()> =
        container(colored_box::<()>().expand()).fill_brush(linear_gradient());
    let mut counter = 0u64;
    let flags = same.rebuild(&before, &mut w, &mut BuildCtx::new(&mut counter));
    assert!(
        !flags.contains(ChangeFlags::PAINT),
        "an unchanged brush does not repaint"
    );
    assert!(!flags.contains(ChangeFlags::LAYOUT));
}

#[test]
fn fill_brush_translates_radial_gradient_centers_into_scene_space() {
    let radial = Gradient::new_radial((50.0, 50.0), 40.0).with_stops([Color::WHITE, Color::BLACK]);
    let view: frust_widgets::ContainerView<()> = colored_box().fill_brush(radial).expand();
    let mut w = build(&view);
    let size = layout_at(&mut w, Size::new(200.0, 100.0));
    let rec = paint_at(&mut w, Point::new(10.0, 20.0), size);

    let Fill::Brush { brush, .. } = &rec.fills[0] else {
        panic!("expected a brush fill, got {:?}", rec.fills[0]);
    };
    let Brush::Gradient(g) = brush else {
        panic!("expected a gradient brush, got {brush:?}");
    };
    let GradientKind::Radial(pos) = &g.kind else {
        panic!("expected a radial gradient, got {:?}", g.kind);
    };
    assert_eq!(
        pos.start_center,
        Point::new(60.0, 70.0),
        "local (50,50) maps to origin + (50,50)"
    );
    assert_eq!(
        pos.end_center,
        Point::new(60.0, 70.0),
        "both centers move by the same offset"
    );
}

#[test]
fn fill_brush_translates_sweep_gradient_center_into_scene_space() {
    let sweep = Gradient::new_sweep((30.0, 40.0), 0.0, std::f32::consts::PI)
        .with_stops([Color::WHITE, Color::BLACK]);
    let view: frust_widgets::ContainerView<()> = colored_box().fill_brush(sweep).expand();
    let mut w = build(&view);
    let size = layout_at(&mut w, Size::new(200.0, 100.0));
    let rec = paint_at(&mut w, Point::new(10.0, 20.0), size);

    let Fill::Brush { brush, .. } = &rec.fills[0] else {
        panic!("expected a brush fill, got {:?}", rec.fills[0]);
    };
    let Brush::Gradient(g) = brush else {
        panic!("expected a gradient brush, got {brush:?}");
    };
    let GradientKind::Sweep(pos) = &g.kind else {
        panic!("expected a sweep gradient, got {:?}", g.kind);
    };
    assert_eq!(
        pos.center,
        Point::new(40.0, 60.0),
        "local (30,40) maps to origin + (30,40)"
    );
}

#[test]
fn fill_brush_passes_an_image_brush_through_unchanged() {
    let image = ImageData {
        data: Blob::from(vec![0u8, 0, 0, 255]),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::Alpha,
        width: 1,
        height: 1,
    };
    let view: frust_widgets::ContainerView<()> = colored_box()
        .fill_brush(Brush::Image(ImageBrush::new(image)))
        .expand();
    let mut w = build(&view);
    let size = layout_at(&mut w, Size::new(200.0, 100.0));
    let rec = paint_at(&mut w, Point::new(10.0, 20.0), size);

    assert_eq!(rec.fills.len(), 1, "one brush fill, nothing else");
    let Fill::Brush { brush, .. } = &rec.fills[0] else {
        panic!(
            "an image brush must take the brush path, got {:?}",
            rec.fills[0]
        );
    };
    let Brush::Image(img) = brush else {
        panic!("expected an image brush, got {brush:?}");
    };
    assert_eq!(
        (img.image.width, img.image.height),
        (1, 1),
        "the image brush is passed through, not rebuilt"
    );
}
