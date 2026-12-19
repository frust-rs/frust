//! Accessibility `Focus` and the `Click` tap fallback aimed at a node inside a hosted surface.
//!
//! The tree is a main-surface tap target covering the whole window, beside a `HostedSurface`
//! whose body holds a text field over a button. A hosted node's bounds are surface-local, so
//! the synthesized pointer pair has to travel as the surface's own overlay events: a pair sent
//! down the main path would land on the main-surface target lying under the same numbers.

use frust_core::accesskit::{Action, NodeId, Role};
use frust_core::{
    BoxConstraints, BuildCtx, ChangeFlags, ChildPod, DiscardScene, EventCtx, EventResult,
    FrameTime, HostedSurface, HostedSurfaceId, InputEvent, LayoutCtx, PaintCtx, PaintScene,
    RenderRoot, SemanticsCtx, SemanticsUpdate, View, Widget, hosted_surface_nodes,
};
use frust_widgets::{GestureDetector, SizedBox, column, semantics, text_input};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(400.0, 300.0);
const SURFACE: Size = Size::new(200.0, 120.0);

#[derive(Default)]
struct Hits {
    main: u32,
    hosted: u32,
    edits: u32,
}

/// The main-surface target and the hosted marker, side by side in one root.
struct Page {
    main: ChildPod,
    marker: ChildPod,
}

impl Widget for Page {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.main.layout_child(ctx, &BoxConstraints::tight(WINDOW));
        self.main.set_origin(Point::ZERO);
        self.marker.layout_child(ctx, &bc.loosen());
        self.marker.set_origin(Point::ZERO);
        bc.max()
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.main.paint_child(ctx, scene);
        self.marker.paint_child(ctx, scene);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(_) => self.main.event_child(ctx, event),
            InputEvent::Overlay(_) => self.marker.event_child(ctx, event),
            _ => {
                let main = self.main.event_child(ctx, event);
                let hosted = self.marker.event_child(ctx, event);
                if main == EventResult::Handled {
                    main
                } else {
                    hosted
                }
            }
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.main.semantics_child(ctx);
        self.marker.semantics_child(ctx);
    }
}

struct App(HostedSurfaceId);

impl View<Hits> for App {
    type Element = Page;

    fn build(&self, ctx: &mut BuildCtx<'_>) -> Page {
        Page {
            main: ChildPod::new(Box::new(
                semantics(
                    GestureDetector(SizedBox::<Hits>(Some(WINDOW.width), Some(WINDOW.height)))
                        .on_tap(|hits: &mut Hits| hits.main += 1),
                )
                .button()
                .label("main target")
                .build(ctx),
            )),
            marker: ChildPod::new(Box::new(HostedSurface::new(
                self.0,
                Box::new(
                    column()
                        .child(
                            text_input("", |hits: &mut Hits, _| hits.edits += 1)
                                .label("hosted field"),
                        )
                        .child(
                            semantics(
                                GestureDetector(SizedBox::<Hits>(Some(SURFACE.width), Some(40.0)))
                                    .on_tap(|hits: &mut Hits| hits.hosted += 1),
                            )
                            .button()
                            .label("hosted button"),
                        )
                        .build(ctx),
                ),
            ))),
        }
    }

    fn rebuild(&self, _: &Self, _: &mut Page, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

struct Fixture {
    root: RenderRoot<Hits, App>,
    hits: Hits,
    id: HostedSurfaceId,
}

impl Fixture {
    fn new(ready: bool) -> Self {
        let id = HostedSurfaceId::next();
        let mut f = Self {
            root: RenderRoot::new(),
            hits: Hits::default(),
            id,
        };
        f.frame();
        f.root.report_hosted_surface(id, Some(SURFACE), ready);
        f.frame();
        f.frame();
        f
    }

    fn frame(&mut self) {
        let id = self.id;
        self.root
            .rebuild(&mut move |_: &mut Hits| App(id), &mut self.hits);
        self.root.layout(WINDOW);
        self.root.paint(&mut DiscardScene, FrameTime::ZERO);
    }

    fn node(&self, label: &str) -> NodeId {
        node_labelled(&self.root.semantics(), label).unwrap_or_else(|| panic!("no node {label}"))
    }

    fn act(&mut self, label: &str, action: Action) -> frust_core::EventOutcome {
        let node = self.node(label);
        self.root
            .perform_accessibility_action(&mut self.hits, node, action)
    }

    fn hosted_holds_focus(&self) -> bool {
        let frames = self.root.hosted_surface_frames();
        assert_eq!(frames.len(), 1);
        frames[0].holds_focus(self.root.focus_epoch())
    }

    fn ime_active(&self) -> bool {
        self.root.ime_state().is_some_and(|ime| ime.active)
    }
}

fn node_labelled(update: &SemanticsUpdate, label: &str) -> Option<NodeId> {
    update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label))
        .map(|(id, _)| *id)
}

#[test]
fn the_hosted_nodes_are_published_under_the_surface() {
    let f = Fixture::new(true);
    let update = f.root.semantics();
    let nodes = hosted_surface_nodes(&update, f.id);
    for label in ["hosted field", "hosted button"] {
        assert!(nodes.contains(&f.node(label)), "{label} is in the surface");
    }
    assert!(!nodes.contains(&f.node("main target")));
    let button = update
        .nodes
        .iter()
        .find(|(id, _)| *id == f.node("hosted button"))
        .map(|(_, node)| node.role());
    assert_eq!(button, Some(Role::Button));
}

#[test]
fn focus_on_a_hosted_text_field_focuses_it() {
    let mut f = Fixture::new(true);
    let outcome = f.act("hosted field", Action::Focus);
    assert!(outcome.handled, "{outcome:?}");
    assert!(f.ime_active(), "the field published IME state");
    assert!(f.hosted_holds_focus(), "the session is inside the surface");
    f.frame();
    assert!(f.hosted_holds_focus(), "and stays there after a paint");
    assert_eq!(
        (f.hits.main, f.hits.hosted),
        (0, 0),
        "no tap fired anywhere"
    );
}

#[test]
fn the_click_fallback_on_a_hosted_node_fires_its_tap_once() {
    let mut f = Fixture::new(true);
    let outcome = f.act("hosted button", Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(f.hits.hosted, 1);
    assert_eq!(
        f.hits.main, 0,
        "the main target under the same numbers was not hit"
    );
    f.frame();
    let again = f.act("hosted button", Action::Click);
    assert!(again.handled);
    assert_eq!(
        f.hits.hosted, 2,
        "the pair left no gesture open: a second one fires too"
    );
}

#[test]
fn a_hosted_action_never_touches_the_main_surface() {
    let mut f = Fixture::new(true);
    f.act("hosted field", Action::Focus);
    f.act("hosted field", Action::Click);
    f.act("hosted button", Action::Focus);
    assert_eq!(f.hits.main, 0);
    assert_eq!(f.hits.hosted, 0, "a focus pair is Down then Cancel: no tap");
}

#[test]
fn the_same_actions_on_a_main_surface_node_still_work() {
    let mut f = Fixture::new(true);
    let outcome = f.act("main target", Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!((f.hits.main, f.hits.hosted), (1, 0));
    let focus = f.act("main target", Action::Focus);
    assert!(focus.handled, "{focus:?}");
    assert_eq!((f.hits.main, f.hits.hosted), (1, 0), "Cancel fires no tap");
}

#[test]
fn a_node_of_a_surface_not_reported_ready_is_refused_without_touching_anything() {
    let mut f = Fixture::new(true);
    let field = f.node("hosted field");
    let button = f.node("hosted button");
    let id = f.id;
    f.root.report_hosted_surface(id, Some(SURFACE), false);
    f.frame();
    for (node, action) in [
        (field, Action::Focus),
        (button, Action::Click),
        (button, Action::Focus),
    ] {
        let outcome = f
            .root
            .perform_accessibility_action(&mut f.hits, node, action);
        assert!(!outcome.handled, "{action:?}: {outcome:?}");
    }
    assert_eq!((f.hits.main, f.hits.hosted), (0, 0));
    assert!(!f.ime_active());
    assert!(!f.hosted_holds_focus());
}
