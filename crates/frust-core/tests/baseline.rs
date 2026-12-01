//! `Widget::baseline` and its `ChildPod` readers: the default answer, the box
//! forward, child-local versus parent coordinates, non-finite filtering, the
//! component forward, and survival across a skipped `layout_child`.

use std::cell::{Cell, RefCell};

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, Component, ComponentView, LayoutCtx, PaintCtx,
    PaintScene, RenderRoot, View, Widget, component,
};
use kurbo::{Point, Size};
use reactive_graph::owner::Owner;

thread_local! {
    static LAYOUTS: Cell<u32> = const { Cell::new(0) };
    static SEEN: RefCell<Vec<Option<f64>>> = const { RefCell::new(Vec::new()) };
}

struct Plain;

impl Widget for Plain {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(10.0, 10.0))
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

struct Based(f64);

impl Widget for Based {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        LAYOUTS.with(|n| n.set(n.get() + 1));
        bc.constrain(Size::new(10.0, 20.0))
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}

    fn baseline(&self) -> Option<f64> {
        Some(self.0)
    }
}

fn laid_out(widget: impl Widget + 'static) -> ChildPod {
    let mut pod = ChildPod::new(Box::new(widget));
    pod.layout_child(
        &mut LayoutCtx::new(),
        &BoxConstraints::loose(Size::new(100.0, 100.0)),
    );
    pod
}

#[test]
fn default_widget_reports_no_baseline() {
    assert_eq!(Plain.baseline(), None);
}

#[test]
fn boxed_widget_forwards_baseline() {
    let once: Box<dyn Widget> = Box::new(Based(7.0));
    let twice: Box<dyn Widget> = Box::new(once);
    assert_eq!(twice.baseline(), Some(7.0));
    let none: Box<dyn Widget> = Box::new(Box::new(Plain) as Box<dyn Widget>);
    assert_eq!(none.baseline(), None);
}

#[test]
fn pod_baseline_is_child_local_and_in_parent_adds_origin_y() {
    let mut pod = laid_out(Based(12.0));
    pod.set_origin(Point::new(5.0, 30.0));
    assert_eq!(pod.baseline(), Some(12.0));
    assert_eq!(pod.baseline_in_parent(), Some(42.0));
    assert_eq!(laid_out(Plain).baseline_in_parent(), None);
}

#[test]
fn pod_filters_non_finite_baseline() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut pod = laid_out(Based(bad));
        pod.set_origin(Point::new(0.0, 3.0));
        assert_eq!(pod.baseline(), None);
        assert_eq!(pod.baseline_in_parent(), None);
    }
}

struct Inner;

impl Component for Inner {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        BasedView(9.0)
    }
}

struct BasedView(f64);

impl<S: 'static> View<S> for BasedView {
    type Element = Based;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Based {
        Based(self.0)
    }

    fn rebuild(&self, prev: &Self, element: &mut Based, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        if self.0 != prev.0 {
            element.0 = self.0;
            ChangeFlags::LAYOUT
        } else {
            ChangeFlags::NONE
        }
    }
}

#[test]
fn component_forwards_child_baseline() {
    let owner = Owner::new();
    owner.set();
    let mut next_id = 0;
    let mut ctx = BuildCtx::new(&mut next_id);
    let view: ComponentView<Inner> = component(Inner);
    let element = <ComponentView<Inner> as View<()>>::build(&view, &mut ctx);
    let mut pod = laid_out(element);
    assert_eq!(pod.baseline(), Some(9.0));
    pod.set_origin(Point::new(0.0, 4.0));
    assert_eq!(pod.baseline_in_parent(), Some(13.0));
}

struct Holder {
    pod: ChildPod,
}

impl Widget for Holder {
    fn layout(&mut self, ctx: &mut LayoutCtx, _bc: &BoxConstraints) -> Size {
        let size = self
            .pod
            .layout_child(ctx, &BoxConstraints::loose(Size::new(80.0, 80.0)));
        SEEN.with(|seen| seen.borrow_mut().push(self.pod.baseline()));
        size
    }

    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
}

struct HolderView;

impl<S: 'static> View<S> for HolderView {
    type Element = Holder;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> Holder {
        Holder {
            pod: ChildPod::new(Box::new(Based(14.0))),
        }
    }

    fn rebuild(&self, _prev: &Self, _el: &mut Holder, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn baseline_survives_a_skipped_layout() {
    let owner = Owner::new();
    owner.set();
    let mut root: RenderRoot<(), HolderView> = RenderRoot::new();
    assert!(root.layout_skip(), "the skip is on by default");
    root.rebuild(&mut |_s: &mut ()| HolderView, &mut ());
    root.layout(Size::new(300.0, 300.0));
    assert_eq!(LAYOUTS.with(Cell::get), 1);

    root.layout(Size::new(300.0, 300.0));
    assert_eq!(LAYOUTS.with(Cell::get), 1, "the leaf's layout was skipped");
    let seen = SEEN.with(|seen| seen.borrow().clone());
    assert_eq!(seen, [Some(14.0), Some(14.0)]);
}
