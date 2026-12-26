//! The shell across its 600 px navigation breakpoint: a resize that swaps the
//! side rail for the bottom bar (closing a foldable) and back must keep the
//! page mounted, with its scroll offset, field text, focus and pushed routes.
//!
//! Headless: the real `PlaygroundApp` on a `RenderRoot`, resized the way a
//! shell does it, by re-providing `WindowMetrics` ahead of the next frame.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use frust::authoring::WindowInsets;
use frust::{
    Component, ComponentView, GetUntracked, Set, View, WindowMetrics, component, provide_context,
};
use frust_core::accesskit::{Node, NodeId, Role};
use frust_core::{
    DiscardScene, FrameTime, InputEvent, Key, KeyEvent, Modifiers, PointerButton, PointerEvent,
    PointerPhase, RenderRoot, ScrollDelta,
};
use frust_reactive::ReactiveRuntime;
use frust_text::TextContext;
use kurbo::{Point, Rect, Size};
use reactive_graph::owner::Owner;

use playground::pages::section_index_for;
use playground::{PlaygroundApp, PlaygroundState};

/// An unfolded 7.6in foldable in portrait, and the same device closed.
const WIDE: Size = Size::new(674.0, 841.0);
const NARROW: Size = Size::new(337.0, 841.0);
const FRAME_MS: u64 = 16;
/// Frames that outlast a section switch or a route push (over one second).
const SETTLE_FRAMES: usize = 70;

/// `PlaygroundApp` that also hands out a clone of its state; every field is a
/// shared handle, so the clone is live.
struct Probe(Rc<RefCell<Option<PlaygroundState>>>);

impl Component for Probe {
    type State = PlaygroundState;

    fn init(&self) -> PlaygroundState {
        let state = PlaygroundApp.init();
        *self.0.borrow_mut() = Some(state.clone());
        state
    }

    fn build(&self, state: &mut PlaygroundState) -> impl View<PlaygroundState> {
        PlaygroundApp.build(state)
    }
}

struct Harness {
    _owner: Owner,
    root: RenderRoot<(), ComponentView<Probe>>,
    handle: Rc<RefCell<Option<PlaygroundState>>>,
    tcx: TextContext,
    size: Size,
    now_ms: u64,
}

impl Harness {
    /// The shell at the wide size, showing `section`.
    fn open(section: &str) -> Self {
        let _ = ReactiveRuntime::init(Arc::new(|| {}));
        let owner = Owner::new();
        owner.set();
        let mut harness = Harness {
            _owner: owner,
            root: RenderRoot::new(),
            handle: Rc::default(),
            tcx: TextContext::new(),
            size: WIDE,
            now_ms: 0,
        };
        harness.resize(WIDE);
        let index = section_index_for(section).expect("a known section");
        harness.state().section.set(index);
        harness.frames(SETTLE_FRAMES);
        harness
    }

    fn state(&self) -> PlaygroundState {
        self.handle.borrow().clone().expect("the shell initialised")
    }

    fn frames(&mut self, count: usize) {
        let handle = self.handle.clone();
        let mut logic = move |_: &mut ()| component(Probe(handle.clone()));
        for _ in 0..count {
            self.now_ms += FRAME_MS;
            self.root.rebuild(&mut logic, &mut ());
            let tcx: &mut dyn Any = &mut self.tcx;
            self.root.layout_with_text(self.size, tcx);
            self.root.paint(
                &mut DiscardScene,
                FrameTime::from_nanos(self.now_ms * 1_000_000),
            );
        }
    }

    fn resize(&mut self, size: Size) {
        self.size = size;
        provide_context(WindowMetrics::new(size, 1.0, WindowInsets::default()));
        self.frames(SETTLE_FRAMES);
        let (rail, bar) = (self.has_button("Notifications"), self.has_label("More"));
        let wide = size == WIDE;
        assert_eq!((rail, bar), (wide, !wide), "(rail, bar) at {size:?}");
    }

    fn event(&mut self, event: InputEvent) {
        self.root.event(&mut (), &event);
    }

    fn tap(&mut self, at: Point) {
        for phase in [PointerPhase::Down, PointerPhase::Up] {
            self.event(InputEvent::Pointer(PointerEvent {
                phase,
                position: at,
                button: PointerButton::Primary,
            }));
        }
        self.frames(SETTLE_FRAMES);
    }

    /// Scroll the shell's own scroll view, the one around every page.
    fn scroll_page(&mut self, dy: f64) {
        self.event(InputEvent::Scroll {
            delta: ScrollDelta::Pixels(0.0, dy),
            position: Point::new(self.size.width - 40.0, self.size.height / 2.0),
        });
        self.frames(SETTLE_FRAMES);
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.event(InputEvent::Key(KeyEvent {
                key: Key::Character(ch.to_string()),
                modifiers: Modifiers::default(),
                repeat: false,
            }));
            self.frames(1);
        }
    }

    /// The published nodes `matches` accepts, in tree order.
    fn nodes(&self, matches: impl Fn(&Node) -> bool) -> Vec<(NodeId, Rect)> {
        self.root
            .semantics()
            .nodes
            .iter()
            .filter(|(_, node)| matches(node))
            .map(|(id, node)| {
                let b = node.bounds().expect("a laid-out node has bounds");
                (*id, Rect::new(b.x0, b.y0, b.x1, b.y1))
            })
            .collect()
    }

    fn has_label(&self, label: &str) -> bool {
        !self.nodes(|n| n.label() == Some(label)).is_empty()
    }

    fn has_button(&self, label: &str) -> bool {
        !self
            .nodes(|n| n.role() == Role::Button && n.label() == Some(label))
            .is_empty()
    }

    fn tap_button(&mut self, label: &str) {
        let at = self.nodes(|n| n.role() == Role::Button && n.label() == Some(label))[0]
            .1
            .center();
        assert!(at.y < self.size.height, "{label} is on screen");
        self.tap(at);
    }

    /// The contents of the text field holding keyboard focus.
    fn focused_text(&self) -> Option<String> {
        let focused = self.root.focus_info()?.node?;
        let update = self.root.semantics();
        let (_, node) = update.nodes.iter().find(|(id, _)| *id == focused)?;
        (node.role() == Role::TextInput).then(|| node.value().unwrap_or_default().to_string())
    }

    /// The window position of the page's first line, which moves with the
    /// shell's own scroll view around every page.
    fn heading_y(&self, heading: &str) -> f64 {
        self.nodes(|n| n.value() == Some(heading))[0].1.y0
    }
}

#[test]
fn a_list_keeps_its_scroll_offset_across_the_breakpoint() {
    let mut h = Harness::open("Scroll");
    h.tap_button("Item #42 (Center)");
    let offset = h.state().scroll_controller.offset();
    assert!(offset > 0.0, "the list scrolled");

    for size in [NARROW, WIDE, NARROW] {
        h.resize(size);
        assert_eq!(h.state().scroll_controller.offset(), offset, "at {size:?}");
        assert_eq!(h.state().scroll_readout.get_untracked().0, offset);
    }
}

#[test]
fn the_page_keeps_its_own_scroll_offset_across_the_breakpoint() {
    let mut h = Harness::open("Forms");
    let top = h.heading_y("Forms");
    h.scroll_page(300.0);
    let scrolled = h.heading_y("Forms");
    assert!(
        scrolled < top - 100.0,
        "the page scrolled: {top} {scrolled}"
    );

    for size in [NARROW, WIDE] {
        h.resize(size);
        assert_eq!(h.heading_y("Forms"), scrolled, "at {size:?}");
    }
}

#[test]
fn a_field_keeps_its_text_and_focus_across_the_breakpoint() {
    let mut h = Harness::open("Forms");
    let field = h.nodes(|n| n.role() == Role::TextInput)[0].1;
    h.tap(field.center());
    h.type_text("hello");
    assert_eq!(h.focused_text().as_deref(), Some("hello"));

    h.resize(NARROW);
    assert_eq!(h.focused_text().as_deref(), Some("hello"));
    // The caret kept its place too: typing goes on where it stopped.
    h.type_text("!");
    assert_eq!(h.state().forms.a.get_untracked(), "hello!");

    h.resize(WIDE);
    assert_eq!(h.focused_text().as_deref(), Some("hello!"));
}

#[test]
fn a_nested_route_survives_the_breakpoint() {
    let mut h = Harness::open("Forms");
    // The button starts below the window's bottom edge.
    let push = "Push full-width route";
    let below = h.nodes(|n| n.label() == Some(push))[0].1.y1 - WIDE.height / 2.0;
    h.scroll_page(below);
    h.tap_button(push);
    assert_eq!(h.state().forms.route.depth(), 2);

    for size in [NARROW, WIDE] {
        h.resize(size);
        assert_eq!(h.state().forms.route.depth(), 2, "at {size:?}");
        assert!(
            !h.nodes(|n| n.value() == Some("Route depth 2")).is_empty(),
            "the pushed page is showing at {size:?}"
        );
    }
}
