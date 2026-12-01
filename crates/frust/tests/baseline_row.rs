//! A `row` set to `CrossAxisAlignment::Baseline` lines a small label, a large monospace number and
//! a small unit up on one text baseline, a custom widget that reports its own baseline joins the
//! line, a child without a baseline sits at the top, and a baseline survives a wrapper and a
//! rebuild. Only `frust` and `frust::authoring` are named.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::cell::Cell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::time::Duration;

use frust::authoring::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx, EventResult, InputEvent, LayoutCtx,
    PaintCtx, PaintScene, SemanticsCtx, View, Widget, build_child, rebuild_child,
    route_event_single, teardown_child,
};
use frust::testing::{Tester, find};
use frust::{CrossAxisAlignment, EdgeInsets, Padding, row, text};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(400.0, 200.0);
const EPS: f64 = 1e-6;
const CUSTOM_BASELINE: f64 = 15.0;

type Seen = Rc<Cell<Option<f64>>>;

/// Wraps a child, records the baseline the child reports during layout, and forwards it.
struct Probe<S, V> {
    child: V,
    seen: Seen,
    _state: PhantomData<fn(&mut S)>,
}

fn probe<S, V>(seen: &Seen, child: V) -> Probe<S, V> {
    Probe {
        child,
        seen: seen.clone(),
        _state: PhantomData,
    }
}

struct ProbeWidget {
    child: ChildPod,
    seen: Seen,
}

impl<S: 'static, V: View<S>> View<S> for Probe<S, V> {
    type Element = ProbeWidget;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> ProbeWidget {
        ProbeWidget {
            child: build_child(&self.child, ctx),
            seen: self.seen.clone(),
        }
    }

    fn rebuild(
        &self,
        prev: &Self,
        element: &mut ProbeWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        rebuild_child(&prev.child, &self.child, &mut element.child, ctx)
    }

    fn teardown(&self, element: &mut ProbeWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut element.child, ctx);
    }
}

impl Widget for ProbeWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        let size = self.child.layout_child(ctx, bc);
        self.child.set_origin(Point::ZERO);
        self.seen.set(self.child.baseline());
        size
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        route_event_single(&mut self.child, ctx, event)
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }

    fn baseline(&self) -> Option<f64> {
        self.child.baseline_in_parent()
    }

    frust::authoring::visit_children!(child);
}

/// A fixed-size leaf; `baseline` is what it reports, `None` for a plain leaf.
struct Block {
    size: Size,
    baseline: Option<f64>,
}

struct BlockWidget {
    size: Size,
    baseline: Option<f64>,
}

impl<S: 'static> View<S> for Block {
    type Element = BlockWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> BlockWidget {
        BlockWidget {
            size: self.size,
            baseline: self.baseline,
        }
    }

    fn rebuild(
        &self,
        _prev: &Self,
        _element: &mut BlockWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl Widget for BlockWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(self.size)
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn baseline(&self) -> Option<f64> {
        self.baseline
    }
}

/// A custom widget reporting its own baseline.
fn custom() -> Block {
    Block {
        size: Size::new(40.0, 20.0),
        baseline: Some(CUSTOM_BASELINE),
    }
}

/// A leaf with no baseline.
fn plain() -> Block {
    Block {
        size: Size::new(30.0, 10.0),
        baseline: None,
    }
}

struct App {
    number_size: f32,
}

#[derive(Default)]
struct Seens {
    label: Seen,
    number: Seen,
    unit: Seen,
    custom: Seen,
    plain: Seen,
    padded_outer: Seen,
    padded_inner: Seen,
}

fn row_of(app: &App, seens: &Seens, padded: bool) -> frust::FlexView<App> {
    let mut r = row()
        .cross_axis(CrossAxisAlignment::Baseline)
        .child(probe(&seens.label, text("Latency").size(12.0)))
        .child(probe(
            &seens.number,
            text("42").size(app.number_size).themed_mono_family(),
        ))
        .child(probe(&seens.unit, text("ms").size(12.0)))
        .child(probe(&seens.custom, custom()))
        .child(probe(&seens.plain, plain()));
    if padded {
        r = r.child(probe(
            &seens.padded_outer,
            Padding(
                EdgeInsets::symmetric(2.0, 6.0),
                probe(&seens.padded_inner, text("pad").size(12.0)),
            ),
        ));
    }
    r
}

fn tester(seens: &Rc<Seens>, number_size: f32, padded: bool) -> Tester<App, impl frust::View<App>> {
    let seens = seens.clone();
    Tester::new(
        App { number_size },
        move |app: &mut App| row_of(app, &seens, padded),
        WINDOW,
    )
}

fn y0<V: frust::View<App>>(t: &Tester<App, V>, finder: &find::Finder) -> f64 {
    t.bounds(finder).y0
}

fn line(y0: f64, seen: &Seen) -> f64 {
    y0 + seen.get().expect("child reports a baseline")
}

fn assert_shared_line<V: frust::View<App>>(t: &Tester<App, V>, s: &Seens) {
    let label = line(y0(t, &find::text("Latency")), &s.label);
    let number = line(y0(t, &find::text("42")), &s.number);
    let unit = line(y0(t, &find::text("ms")), &s.unit);
    assert!(
        (label - number).abs() < EPS,
        "label {label} vs number {number}"
    );
    assert!(
        (unit - number).abs() < EPS,
        "unit {unit} vs number {number}"
    );
}

#[test]
fn label_number_unit_share_one_baseline() {
    let seens = Rc::new(Seens::default());
    let t = tester(&seens, 30.0, false);
    assert_shared_line(&t, &seens);
    let label_y0 = y0(&t, &find::text("Latency"));
    let unit_y0 = y0(&t, &find::text("ms"));
    assert!(label_y0 > 0.0, "the small label sits below the row top");
    assert!(
        (label_y0 - unit_y0).abs() < EPS,
        "both 12 px texts share a top"
    );
    assert_eq!(
        y0(&t, &find::text("42")),
        0.0,
        "the largest text defines the top"
    );
    t.assert_no_text_overflow();
}

#[test]
fn custom_widget_joins_the_line() {
    let seens = Rc::new(Seens::default());
    let t = tester(&seens, 30.0, false);
    assert_eq!(seens.custom.get(), Some(CUSTOM_BASELINE));
    let custom_y0 = y0(&t, &find::by_type::<BlockWidget>());
    let number = line(y0(&t, &find::text("42")), &seens.number);
    assert!((custom_y0 + CUSTOM_BASELINE - number).abs() < EPS);
    t.assert_no_text_overflow();
}

#[test]
fn child_without_baseline_is_top_aligned() {
    let seens = Rc::new(Seens::default());
    let t = tester(&seens, 30.0, false);
    assert_eq!(seens.plain.get(), None);
    let found = t.find(&find::by_type::<BlockWidget>());
    let plain_y0 = found
        .iter()
        .map(|m| m.bounds)
        .find(|b| (b.width() - 30.0).abs() < EPS)
        .expect("the plain block is in the tree")
        .y0;
    assert_eq!(plain_y0, 0.0);
}

#[test]
fn padding_wrapped_text_stays_aligned() {
    let seens = Rc::new(Seens::default());
    let t = tester(&seens, 30.0, true);
    assert_shared_line(&t, &seens);
    let number = line(y0(&t, &find::text("42")), &seens.number);
    let inner = seens.padded_inner.get().expect("inner baseline");
    let outer = seens.padded_outer.get().expect("outer baseline");
    assert!(
        (outer - (inner + 6.0)).abs() < EPS,
        "padding adds its top inset"
    );
    let padded = line(y0(&t, &find::text("pad")), &seens.padded_inner);
    assert!(
        (padded - number).abs() < EPS,
        "padded {padded} vs number {number}"
    );
    t.assert_no_text_overflow();
}

#[test]
fn rebuild_changing_number_size_realigns() {
    let seens = Rc::new(Seens::default());
    let mut t = tester(&seens, 30.0, false);
    assert_shared_line(&t, &seens);
    t.state_mut().number_size = 20.0;
    t.pump(Duration::from_millis(16));
    assert_shared_line(&t, &seens);
    assert_eq!(y0(&t, &find::text("42")), 0.0, "still the largest text");
    t.assert_no_text_overflow();
}
