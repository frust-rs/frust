//! A floated `overlay_portal` surface follows the reach of the page that owns
//! it. Pushing a route on the navigator above that page covers it, so the
//! float stops painting and stops taking taps; popping brings it back. Each
//! case asserts both halves: the surface's paint registration (a paint counter
//! in the floated pod, which only runs while the root holds an entry for it)
//! and input (which probe a tap at the float's rect reaches).

use std::cell::Cell;
use std::rc::Rc;

use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, DiscardScene, EventCtx, EventResult, FrameTime,
    InputEvent, LayoutCtx, PaintCtx, PaintScene, PointerButton, PointerEvent, PointerPhase,
    RenderRoot, View, Widget,
};
use frust_widgets::{
    NavigatorController, NavigatorView, OverlayAlign, OverlayPlacement, OverlaySide, indexed_stack,
    navigator, overlay_host, overlay_portal, row,
};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(400.0, 600.0);
/// Inside the float's rect (it sits at the padded top-left of its anchor).
const TAP: Point = Point::new(40.0, 20.0);

/// Counts what a probe saw: presses that reached it, and paints.
#[derive(Default)]
struct Counts {
    downs: Cell<u32>,
    paints: Cell<u32>,
}

type Shared = Rc<Counts>;

fn counts() -> Shared {
    Rc::new(Counts::default())
}

/// A widget that swallows a press and counts it. `fixed` is its size, or it
/// fills what it is offered.
struct Probe {
    counts: Shared,
    fixed: Option<Size>,
}

struct ProbeWidget {
    counts: Shared,
    fixed: Option<Size>,
}

impl View<()> for Probe {
    type Element = ProbeWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ProbeWidget {
        ProbeWidget {
            counts: Rc::clone(&self.counts),
            fixed: self.fixed,
        }
    }
    fn rebuild(
        &self,
        _prev: &Self,
        element: &mut ProbeWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        element.counts = Rc::clone(&self.counts);
        element.fixed = self.fixed;
        ChangeFlags::NONE
    }
}

impl Widget for ProbeWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        match self.fixed {
            Some(size) => bc.constrain(size),
            None => bc.max(),
        }
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.counts.paints.set(self.counts.paints.get() + 1);
        scene.fill_rect(ctx.origin(), ctx.size(), peniko::Color::BLACK);
    }
    fn event(&mut self, _ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if let InputEvent::Pointer(p) = event
            && p.phase == PointerPhase::Down
        {
            self.counts.downs.set(self.counts.downs.get() + 1);
            return EventResult::Handled;
        }
        EventResult::Ignored
    }
}

fn fill(counts: &Shared) -> Probe {
    Probe {
        counts: Rc::clone(counts),
        fixed: None,
    }
}

/// A page whose content is a window-filling probe with a float anchored to it.
/// The float is a small probe of its own.
fn floated_page(page: &Shared, pod: &Shared, keep: bool) -> frust_widgets::OverlayPortalView<()> {
    overlay_portal(fill(page))
        .overlay(Some(Probe {
            counts: Rc::clone(pod),
            fixed: Some(Size::new(80.0, 30.0)),
        }))
        .placement(
            OverlayPlacement::on(OverlaySide::Top)
                .offset(0.0)
                .align(OverlayAlign::Start),
        )
        .keep_when_covered(keep)
}

fn press<V: View<()>>(root: &mut RenderRoot<(), V>, at: Point) {
    root.event(
        &mut (),
        &InputEvent::Pointer(PointerEvent {
            phase: PointerPhase::Down,
            position: at,
            button: PointerButton::Primary,
        }),
    );
}

/// One frame: rebuild with `app`, lay out, paint.
fn frame<V: View<()>>(root: &mut RenderRoot<(), V>, app: &mut impl FnMut(&mut ()) -> V) {
    root.rebuild(app, &mut ());
    root.layout(WINDOW);
    root.paint(&mut DiscardScene, FrameTime::ZERO);
}

/// Paint with no rebuild and report whether `pod` painted this frame.
fn pod_paints<V: View<()>>(root: &mut RenderRoot<(), V>, pod: &Shared) -> bool {
    pod.paints.set(0);
    root.layout(WINDOW);
    root.paint(&mut DiscardScene, FrameTime::ZERO);
    pod.paints.get() > 0
}

/// Press at the float's rect and return who took it as `(pod, page)` presses.
fn tap_float<V: View<()>>(root: &mut RenderRoot<(), V>, pod: &Shared, page: &Shared) -> (u32, u32) {
    pod.downs.set(0);
    page.downs.set(0);
    press(root, TAP);
    (pod.downs.get(), page.downs.get())
}

type AppLogic = Box<dyn FnMut(&mut ()) -> NavigatorView<()>>;

/// A root navigator (an overlay host) whose root page is the floated page.
struct Rig {
    controller: NavigatorController<()>,
    root: RenderRoot<(), NavigatorView<()>>,
    app: AppLogic,
    pod: Shared,
    root_page: Shared,
    top: Shared,
}

fn rig(keep: bool) -> Rig {
    let controller: NavigatorController<()> = NavigatorController::new();
    let pod = counts();
    let root_page = counts();
    let top = counts();
    let app = {
        let controller = controller.clone();
        let pod = Rc::clone(&pod);
        let root_page = Rc::clone(&root_page);
        move |_: &mut ()| {
            let pod = Rc::clone(&pod);
            let root_page = Rc::clone(&root_page);
            overlay_host(&controller, move || floated_page(&root_page, &pod, keep))
        }
    };
    let mut rig = Rig {
        controller,
        root: RenderRoot::new(),
        app: Box::new(app),
        pod,
        root_page,
        top,
    };
    frame(&mut rig.root, &mut rig.app);
    rig
}

impl Rig {
    fn frame(&mut self) {
        frame(&mut self.root, &mut self.app);
    }
    fn float_painted(&mut self) -> bool {
        pod_paints(&mut self.root, &self.pod)
    }
    fn tap(&mut self) -> (u32, u32) {
        tap_float(&mut self.root, &self.pod, &self.root_page)
    }
}

fn assert_float_shows(rig: &mut Rig) {
    assert!(rig.float_painted(), "the float registers and paints");
    assert_eq!(rig.tap(), (1, 0), "a tap at its rect reaches the float");
}

fn assert_float_hidden(rig: &mut Rig) {
    assert!(!rig.float_painted(), "the float registers nothing");
    rig.top.downs.set(0);
    assert_eq!(rig.tap(), (0, 0), "the covered page gets nothing");
    assert_eq!(rig.top.downs.get(), 1, "the tap lands on the pushed page");
}

#[test]
fn a_float_hides_under_a_transparent_push_and_returns_on_pop() {
    let mut rig = rig(false);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push_transparent(move || fill(&top));
    rig.frame();
    assert_float_hidden(&mut rig);

    rig.controller.pop();
    rig.frame();
    assert_float_shows(&mut rig);
}

#[test]
fn a_float_hides_under_an_opaque_push_and_returns_on_pop() {
    let mut rig = rig(false);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push(move || fill(&top));
    rig.frame();
    assert_float_hidden(&mut rig);

    rig.controller.pop();
    rig.frame();
    assert_float_shows(&mut rig);
}

#[test]
fn a_float_in_a_nested_navigator_hides_when_the_root_navigator_pushes() {
    let controller: NavigatorController<()> = NavigatorController::new();
    let inner: NavigatorController<()> = NavigatorController::new();
    let pod = counts();
    let page = counts();
    let top = counts();
    let nested_builds = Rc::new(Cell::new(0u32));
    let root_builds = Rc::new(Cell::new(0u32));
    let mut app = {
        let controller = controller.clone();
        let inner = inner.clone();
        let pod = Rc::clone(&pod);
        let page = Rc::clone(&page);
        let nested_builds = Rc::clone(&nested_builds);
        let root_builds = Rc::clone(&root_builds);
        move |_: &mut ()| {
            let inner = inner.clone();
            let pod = Rc::clone(&pod);
            let page = Rc::clone(&page);
            let nested_builds = Rc::clone(&nested_builds);
            let root_builds = Rc::clone(&root_builds);
            overlay_host(&controller, move || {
                root_builds.set(root_builds.get() + 1);
                let pod = Rc::clone(&pod);
                let page = Rc::clone(&page);
                let nested_builds = Rc::clone(&nested_builds);
                navigator(&inner, move || {
                    nested_builds.set(nested_builds.get() + 1);
                    floated_page(&page, &pod, false)
                })
            })
        }
    };
    let mut root: RenderRoot<(), NavigatorView<()>> = RenderRoot::new();
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &page), (1, 0));
    // The nested navigator re-runs its page builder only as part of the root
    // page's own rebuild; the push adds none of its own, and hiding the float
    // needs none.
    let nested_before = nested_builds.get();
    let root_before = root_builds.get();
    let pushed = Rc::clone(&top);
    controller.push_transparent(move || fill(&pushed));
    root.rebuild(&mut app, &mut ());
    root.layout(WINDOW);
    assert!(
        root_builds.get() > root_before,
        "the root page was reconciled"
    );
    assert_eq!(
        nested_builds.get() - nested_before,
        root_builds.get() - root_before,
        "the nested navigator rebuilt only along with its host page"
    );
    root.paint(&mut DiscardScene, FrameTime::ZERO);
    assert!(!pod_paints(&mut root, &pod), "the float registers nothing");
    assert_eq!(tap_float(&mut root, &pod, &page), (0, 0));
    assert_eq!(top.downs.get(), 1, "the tap lands on the pushed page");

    controller.pop();
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &page), (1, 0));
}

#[test]
fn a_float_on_an_unselected_indexed_stack_tab_is_gone() {
    let selected = Rc::new(Cell::new(Some(0usize)));
    let pod = counts();
    let tab0 = counts();
    let tab1 = counts();
    let mut app = {
        let selected = Rc::clone(&selected);
        let pod = Rc::clone(&pod);
        let tab0 = Rc::clone(&tab0);
        let tab1 = Rc::clone(&tab1);
        move |_: &mut ()| {
            indexed_stack(selected.get())
                .child(floated_page(&tab0, &pod, false))
                .child(fill(&tab1))
        }
    };
    let mut root: RenderRoot<(), _> = RenderRoot::new();
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &tab0), (1, 0));

    selected.set(Some(1));
    frame(&mut root, &mut app);
    assert!(!pod_paints(&mut root, &pod), "the float registers nothing");
    tab1.downs.set(0);
    assert_eq!(tap_float(&mut root, &pod, &tab0), (0, 0));
    assert_eq!(tab1.downs.get(), 1, "the tap lands on the selected tab");

    selected.set(Some(0));
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &tab0), (1, 0));
}

#[test]
fn keep_when_covered_keeps_the_float_above_a_transparent_push() {
    let mut rig = rig(true);
    assert_float_shows(&mut rig);

    let top = Rc::clone(&rig.top);
    rig.controller.push_transparent(move || fill(&top));
    rig.frame();
    assert!(rig.float_painted(), "the float stays registered");
    assert_eq!(rig.tap(), (1, 0), "a tap at its rect still reaches it");
    assert_eq!(rig.top.downs.get(), 0, "the pushed page is under the float");
}

/// The known limit: reach follows the page chain, so a float whose owner is not
/// under the navigator that pushed is not covered by that push.
#[test]
fn a_float_beside_the_navigator_that_pushed_stays_known_limit() {
    let pushing: NavigatorController<()> = NavigatorController::new();
    let owning: NavigatorController<()> = NavigatorController::new();
    let pod = counts();
    let page = counts();
    let side = counts();
    let top = counts();
    let mut app = {
        let pushing = pushing.clone();
        let owning = owning.clone();
        let pod = Rc::clone(&pod);
        let page = Rc::clone(&page);
        let side = Rc::clone(&side);
        move |_: &mut ()| {
            let pod = Rc::clone(&pod);
            let page = Rc::clone(&page);
            let side = Rc::clone(&side);
            row()
                .flex(
                    1,
                    navigator(&owning, move || floated_page(&page, &pod, false)),
                )
                .flex(1, navigator(&pushing, move || fill(&side)))
        }
    };
    let mut root: RenderRoot<(), _> = RenderRoot::new();
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod));
    assert_eq!(tap_float(&mut root, &pod, &page), (1, 0));

    let pushed = Rc::clone(&top);
    pushing.push(move || fill(&pushed));
    frame(&mut root, &mut app);
    assert!(pod_paints(&mut root, &pod), "the float stays registered");
    assert_eq!(tap_float(&mut root, &pod, &page), (1, 0));
}
