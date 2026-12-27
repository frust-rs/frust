//! `ignore_pointer`: pointer input kept from the child and passed on beneath or absorbed, the
//! press and hover ended when it turns on, and everything else left as the bare child has it.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use frust_core::accesskit::{Action, Node, NodeId, Role};
use frust_core::event::{FileDropEvent, FileDropPhase, PointerId, ScaleEvent, ScalePhase};
use frust_core::{
    AnyView, BoxConstraints, BuildCtx, ChangeFlags, DiscardScene, EventCtx, EventOutcome,
    EventResult, FrameTime, InputEvent, Key, KeyEvent, LayoutCtx, Modifiers, PaintCtx, PaintScene,
    PointerButton, PointerEvent, PointerPhase, RenderRoot, ScrollDelta, SemanticsCtx, View, Widget,
    any,
};
use frust_text::TextContext;
use frust_widgets::{
    OverlayPlacement, OverlaySide, button, custom_scroll_view, ignore_pointer, mouse_region,
    overlay_portal, row, semantics, sliver_box, stack, with_baseline,
};
use kurbo::{Point, Size};

const WINDOW: Size = Size::new(400.0, 600.0);
const LEAF: Size = Size::new(80.0, 40.0);
const INSIDE: Point = Point::new(20.0, 10.0);

#[derive(Default)]
struct App {
    ignoring: bool,
    absorb: bool,
    presses: u32,
    beneath: u32,
}

/// What a [`Leaf`] saw. Shared, because a `Cancel` must not touch the app state.
#[derive(Default)]
struct Seen {
    /// Every hit-tested event, by name.
    input: RefCell<Vec<&'static str>>,
    keys: Cell<u32>,
    fired: Cell<u32>,
    hovered: Cell<bool>,
    focused: Cell<bool>,
}

impl Seen {
    fn take(&self) -> Vec<&'static str> {
        self.input.take()
    }
}

/// An 80x40 control: captures a press, fires on the release, takes focus on the press and hover on
/// a move.
struct Leaf(Rc<Seen>);

struct LeafWidget {
    seen: Rc<Seen>,
    pressed: bool,
}

impl View<App> for Leaf {
    type Element = LeafWidget;

    fn build(&self, _ctx: &mut BuildCtx<'_>) -> LeafWidget {
        LeafWidget {
            seen: Rc::clone(&self.0),
            pressed: false,
        }
    }

    fn rebuild(&self, _: &Self, _: &mut LeafWidget, _: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

impl LeafWidget {
    fn log(&self, name: &'static str) -> EventResult {
        self.seen.input.borrow_mut().push(name);
        EventResult::Handled
    }
}

impl Widget for LeafWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(LEAF)
    }

    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.seen.hovered.set(ctx.is_hovered());
        self.seen.focused.set(ctx.has_focus());
        scene.fill_rect(ctx.origin(), ctx.size(), peniko::Color::BLACK);
    }

    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        match event {
            InputEvent::Pointer(p) => match p.phase {
                PointerPhase::Down => {
                    self.pressed = true;
                    ctx.capture_pointer();
                    ctx.request_focus();
                    self.log("down")
                }
                PointerPhase::Move => {
                    ctx.claim_hover();
                    self.log("move")
                }
                PointerPhase::Up => {
                    if std::mem::take(&mut self.pressed) {
                        self.seen.fired.set(self.seen.fired.get() + 1);
                    }
                    self.log("up")
                }
                PointerPhase::Cancel => {
                    self.pressed = false;
                    self.log("cancel")
                }
            },
            InputEvent::Scroll { .. } => self.log("scroll"),
            InputEvent::Scale(_) => self.log("scale"),
            InputEvent::FileDrop(drop) if drop.phase != FileDropPhase::Ended => self.log("drop"),
            InputEvent::Key(_) => {
                self.seen.keys.set(self.seen.keys.get() + 1);
                EventResult::Handled
            }
            _ => EventResult::Ignored,
        }
    }

    fn semantics(&self, ctx: &mut SemanticsCtx) {
        ctx.push_node(Role::Button, |node| node.set_label("leaf"));
    }
}

struct Harness<F> {
    root: RenderRoot<App, AnyView<App>>,
    logic: F,
    app: App,
    text: TextContext,
}

impl<F: FnMut(&mut App) -> AnyView<App>> Harness<F> {
    fn new(app: App, logic: F) -> Self {
        let mut h = Self {
            root: RenderRoot::new(),
            logic,
            app,
            text: TextContext::new(),
        };
        h.frame();
        h
    }

    fn frame(&mut self) {
        self.root.rebuild(&mut self.logic, &mut self.app);
        self.root
            .layout_with_text(WINDOW, &mut self.text as &mut dyn Any);
        self.root.paint(&mut DiscardScene, FrameTime::ZERO);
    }

    fn set_ignoring(&mut self, ignoring: bool) {
        self.app.ignoring = ignoring;
        self.frame();
    }

    fn send(&mut self, event: InputEvent) -> EventOutcome {
        self.root.event(&mut self.app, &event)
    }

    fn pointer(&mut self, phase: PointerPhase, position: Point) -> EventOutcome {
        self.send(InputEvent::Pointer(PointerEvent {
            phase,
            position,
            button: PointerButton::Primary,
        }))
    }

    fn press(&mut self, position: Point) {
        self.pointer(PointerPhase::Down, position);
        self.pointer(PointerPhase::Up, position);
    }

    fn key(&mut self) {
        self.send(InputEvent::Key(KeyEvent {
            key: Key::Character("a".into()),
            modifiers: Modifiers::NONE,
            repeat: false,
        }));
    }
}

fn ignoring(absorb: bool) -> App {
    App {
        ignoring: true,
        absorb,
        ..App::default()
    }
}

fn wrapped(app: &App, child: impl View<App>) -> impl View<App> {
    ignore_pointer(child)
        .ignoring(app.ignoring)
        .absorb(app.absorb)
}

/// A wrapped [`Leaf`] alone.
fn leaf_harness(app: App) -> (Harness<impl FnMut(&mut App) -> AnyView<App>>, Rc<Seen>) {
    let seen = Rc::new(Seen::default());
    let leaf = Rc::clone(&seen);
    let h = Harness::new(app, move |app: &mut App| {
        any(row().child(wrapped(app, Leaf(Rc::clone(&leaf)))))
    });
    (h, seen)
}

/// Two buttons in one place, the top one wrapped.
fn stacked(app: &mut App) -> AnyView<App> {
    any(stack()
        .child(button("Under", |app: &mut App| app.beneath += 1))
        .child(wrapped(
            app,
            button("Under", |app: &mut App| app.presses += 1),
        )))
}

/// One of each hit-tested event, at `INSIDE`.
fn every_input() -> Vec<InputEvent> {
    let pointer = |phase| PointerEvent {
        phase,
        position: INSIDE,
        button: PointerButton::Primary,
    };
    vec![
        InputEvent::Pointer(pointer(PointerPhase::Move)),
        InputEvent::Pointer(pointer(PointerPhase::Down)),
        InputEvent::Pointer(pointer(PointerPhase::Up)),
        InputEvent::Pointer(pointer(PointerPhase::Cancel)),
        InputEvent::PointerContact {
            pointer_id: PointerId::touch(0),
            event: pointer(PointerPhase::Down),
        },
        InputEvent::PointerContact {
            pointer_id: PointerId::touch(0),
            event: pointer(PointerPhase::Up),
        },
        InputEvent::Scroll {
            position: INSIDE,
            delta: ScrollDelta::Pixels(0.0, 10.0),
        },
        InputEvent::Scale(ScaleEvent {
            focal: INSIDE,
            phase: ScalePhase::Update,
            scale_delta: 1.1,
            velocity: 0.0,
            rotation_delta: 0.0,
        }),
        InputEvent::FileDrop(FileDropEvent {
            phase: FileDropPhase::Hover,
            position: INSIDE,
            paths: Vec::new(),
        }),
    ]
}

#[test]
fn a_button_is_pressed_only_while_not_ignoring() {
    let mut h = Harness::new(ignoring(false), stacked);
    h.press(INSIDE);
    assert_eq!((h.app.presses, h.app.beneath), (0, 1));
    h.set_ignoring(false);
    h.press(INSIDE);
    assert_eq!((h.app.presses, h.app.beneath), (1, 1));
}

#[test]
fn the_wrapper_ignores_and_does_not_absorb_by_default() {
    let mut h = Harness::new(App::default(), |_: &mut App| {
        any(stack()
            .child(button("Under", |app: &mut App| app.beneath += 1))
            .child(ignore_pointer(button("Under", |app: &mut App| {
                app.presses += 1
            }))))
    });
    h.press(INSIDE);
    assert_eq!((h.app.presses, h.app.beneath), (0, 1));
}

#[test]
fn absorb_decides_whether_a_button_beneath_is_pressed() {
    for (absorb, beneath) in [(false, 1), (true, 0)] {
        let mut h = Harness::new(ignoring(absorb), stacked);
        h.press(INSIDE);
        assert_eq!(
            (h.app.presses, h.app.beneath),
            (0, beneath),
            "absorb({absorb})"
        );
    }
}

#[test]
fn no_kind_of_pointer_input_reaches_the_child() {
    for absorb in [false, true] {
        let (mut h, seen) = leaf_harness(ignoring(absorb));
        for event in every_input() {
            let handled = h.send(event.clone()).handled;
            assert_eq!(handled, absorb, "{event:?}");
        }
        assert_eq!(seen.take(), Vec::<&str>::new(), "absorb({absorb})");
        // Beside the wrapper nothing is absorbed.
        let beside = Point::new(LEAF.width + 5.0, 10.0);
        assert!(!h.pointer(PointerPhase::Down, beside).handled);
    }
}

#[test]
fn not_ignoring_delivers_every_input_whatever_absorb_says() {
    let (mut h, seen) = leaf_harness(App {
        absorb: true,
        ..App::default()
    });
    for event in every_input() {
        h.send(event);
    }
    assert_eq!(
        seen.take(),
        vec![
            "move", "down", "up", "cancel", "down", "up", "scroll", "scale", "drop"
        ]
    );
}

#[test]
fn turning_it_on_cancels_a_held_press() {
    for absorb in [false, true] {
        let (mut h, seen) = leaf_harness(App {
            absorb,
            ..App::default()
        });
        h.pointer(PointerPhase::Down, INSIDE);
        h.set_ignoring(true);
        assert_eq!(seen.take(), vec!["down", "cancel"]);
        h.pointer(PointerPhase::Move, INSIDE);
        h.pointer(PointerPhase::Up, INSIDE);
        h.frame();
        assert_eq!(seen.take(), Vec::<&str>::new(), "one cancel, nothing after");
        assert_eq!(seen.fired.get(), 0);

        h.set_ignoring(false);
        h.press(INSIDE);
        assert_eq!(seen.fired.get(), 1, "the next press works again");
    }
}

#[test]
fn a_button_held_when_it_turns_on_does_not_fire() {
    let mut h = Harness::new(App::default(), stacked);
    h.pointer(PointerPhase::Down, INSIDE);
    h.set_ignoring(true);
    h.pointer(PointerPhase::Up, INSIDE);
    assert_eq!((h.app.presses, h.app.beneath), (0, 0));
}

#[test]
fn turning_it_on_ends_the_hover_under_a_resting_pointer() {
    let (mut h, seen) = leaf_harness(App::default());
    h.pointer(PointerPhase::Move, INSIDE);
    h.frame();
    assert!(seen.hovered.get());
    h.set_ignoring(true);
    assert!(!seen.hovered.get(), "with no pointer event in between");
    h.pointer(PointerPhase::Move, INSIDE);
    h.frame();
    assert!(!seen.hovered.get());
    h.set_ignoring(false);
    h.pointer(PointerPhase::Move, INSIDE);
    h.frame();
    assert!(seen.hovered.get());
}

#[test]
fn a_region_around_the_wrapper_still_hovers() {
    let entered = Rc::new(Cell::new(0));
    let count = Rc::clone(&entered);
    let mut h = Harness::new(ignoring(false), move |app: &mut App| {
        let count = Rc::clone(&count);
        any(row().child(
            mouse_region(wrapped(app, Leaf(Rc::default())))
                .on_enter(move |_: &mut App| count.set(count.get() + 1)),
        ))
    });
    h.pointer(PointerPhase::Move, INSIDE);
    assert_eq!(entered.get(), 1);
}

#[test]
fn keyboard_focus_survives_turning_it_on() {
    let (mut h, seen) = leaf_harness(App::default());
    h.press(INSIDE);
    // Hovered too, so ending the hover must leave the focus path standing.
    h.pointer(PointerPhase::Move, INSIDE);
    h.frame();
    assert!(seen.focused.get() && seen.hovered.get());
    h.set_ignoring(true);
    assert!(h.root.is_focus_active());
    assert!(seen.focused.get() && !seen.hovered.get());
    h.key();
    assert_eq!(seen.keys.get(), 1);
}

/// The published nodes with their ids.
fn nodes<F: FnMut(&mut App) -> AnyView<App>>(h: &Harness<F>) -> Vec<(NodeId, Node)> {
    h.root.semantics().nodes
}

#[test]
fn layout_and_semantics_are_the_bare_childs() {
    let child = || semantics(with_baseline(12.0, Leaf(Rc::default()))).label("wrapped");
    let mut bare = Harness::new(App::default(), move |_: &mut App| {
        any(row().child(child()).child(button("Next", |_: &mut App| {})))
    });
    for ignoring in [false, true] {
        let app = App {
            ignoring,
            ..App::default()
        };
        let mut h = Harness::new(app, move |app: &mut App| {
            any(row()
                .child(wrapped(app, child()))
                .child(button("Next", |_: &mut App| {})))
        });
        bare.frame();
        h.frame();
        // Bounds are part of a node, so this compares size and placement as well.
        let strip = |nodes: Vec<(NodeId, Node)>| -> Vec<(Role, Option<String>, Option<_>)> {
            nodes
                .iter()
                .map(|(_, n)| (n.role(), n.label().map(str::to_owned), n.bounds()))
                .collect()
        };
        let published = strip(nodes(&h));
        assert!(published.iter().any(|n| n.1.as_deref() == Some("wrapped")));
        assert_eq!(published, strip(nodes(&bare)));
    }
}

#[test]
fn the_child_keeps_its_accessibility_node_when_it_turns_on() {
    let (mut h, _) = leaf_harness(App::default());
    let before = nodes(&h);
    h.pointer(PointerPhase::Move, INSIDE);
    h.frame();
    h.set_ignoring(true);
    assert_eq!(nodes(&h), before);
}

#[test]
fn an_accessibility_action_reaches_the_child() {
    let mut h = Harness::new(ignoring(true), |app: &mut App| {
        any(wrapped(
            app,
            semantics(Leaf(Rc::default()))
                .label("dial")
                .on_increment(|app: &mut App| app.presses += 1),
        ))
    });
    let id = nodes(&h)
        .iter()
        .find(|(_, n)| n.label() == Some("dial"))
        .map(|(id, _)| *id)
        .expect("published");
    let outcome = h
        .root
        .perform_accessibility_action(&mut h.app, id, Action::Increment);
    assert!(outcome.handled);
    assert_eq!(h.app.presses, 1);
}

/// The id of the one published node labelled `label`.
fn labelled<F: FnMut(&mut App) -> AnyView<App>>(h: &Harness<F>, label: &str) -> NodeId {
    let found: Vec<_> = nodes(h)
        .iter()
        .filter(|(_, n)| n.label() == Some(label))
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(found.len(), 1, "nodes labelled {label:?}");
    found[0]
}

/// Perform `action` on a wrapped control that offers Click but has no handler for it, stacked on a
/// bare [`Leaf`]. Returns whether it was handled, then what the control and the leaf beneath saw.
fn act_on_tap_fallback(app: App, action: Action) -> (bool, Rc<Seen>, Rc<Seen>) {
    let (top, under) = (Rc::new(Seen::default()), Rc::new(Seen::default()));
    let (top_leaf, under_leaf) = (Rc::clone(&top), Rc::clone(&under));
    let mut h = Harness::new(app, move |app: &mut App| {
        any(stack().child(Leaf(Rc::clone(&under_leaf))).child(wrapped(
            app,
            semantics(Leaf(Rc::clone(&top_leaf))).button().label("top"),
        )))
    });
    let id = labelled(&h, "top");
    let outcome = h.root.perform_accessibility_action(&mut h.app, id, action);
    h.frame();
    (outcome.handled, top, under)
}

#[test]
fn an_accessibility_click_delivered_as_a_tap_fires_the_control_while_not_ignoring() {
    let (handled, top, under) = act_on_tap_fallback(App::default(), Action::Click);
    assert!(handled);
    assert_eq!((top.fired.get(), under.fired.get()), (1, 0));
}

#[test]
fn an_accessibility_click_delivered_as_a_tap_fires_the_control_beneath_instead() {
    let (handled, top, under) = act_on_tap_fallback(ignoring(false), Action::Click);
    assert!(handled);
    assert_eq!(top.take(), Vec::<&str>::new());
    assert_eq!(under.take(), vec!["down", "up"]);
    assert_eq!((top.fired.get(), under.fired.get()), (0, 1));
}

#[test]
fn an_absorbed_accessibility_click_fires_nothing() {
    let (_, top, under) = act_on_tap_fallback(ignoring(true), Action::Click);
    assert_eq!(top.take(), Vec::<&str>::new());
    assert_eq!(under.take(), Vec::<&str>::new());
}

#[test]
fn an_accessibility_focus_goes_beneath_unless_absorbed() {
    let (_, top, under) = act_on_tap_fallback(App::default(), Action::Focus);
    assert!(top.focused.get() && !under.focused.get());

    let (_, top, under) = act_on_tap_fallback(ignoring(false), Action::Focus);
    assert_eq!(top.take(), Vec::<&str>::new());
    assert_eq!(under.take(), vec!["down", "cancel"]);
    assert!(!top.focused.get() && under.focused.get());

    let (_, top, under) = act_on_tap_fallback(ignoring(true), Action::Focus);
    assert_eq!(top.take(), Vec::<&str>::new());
    assert_eq!(under.take(), Vec::<&str>::new());
    assert!(!top.focused.get() && !under.focused.get());
}

#[test]
fn a_button_answers_an_accessibility_click_even_inside_an_unmerged_disabled_wrapper() {
    for disabled in [false, true] {
        let mut h = Harness::new(ignoring(true), move |app: &mut App| {
            any(row().child(wrapped(
                app,
                semantics(button("Send", |app: &mut App| app.presses += 1)).disabled(disabled),
            )))
        });
        let id = labelled(&h, "Send");
        let outcome = h
            .root
            .perform_accessibility_action(&mut h.app, id, Action::Click);
        assert!(outcome.handled);
        assert_eq!(h.app.presses, 1, "disabled({disabled})");
    }
}

#[test]
fn a_button_published_as_one_disabled_node_offers_no_click_and_does_not_fire() {
    let mut h = Harness::new(ignoring(true), |app: &mut App| {
        any(row().child(wrapped(
            app,
            semantics(button("Send", |app: &mut App| app.presses += 1))
                .button()
                .label("Send")
                .disabled(true),
        )))
    });
    assert!(
        nodes(&h)
            .iter()
            .all(|(_, n)| !n.supports_action(Action::Click))
    );
    let id = labelled(&h, "Send");
    h.root
        .perform_accessibility_action(&mut h.app, id, Action::Click);
    assert_eq!(h.app.presses, 0);
}

#[test]
fn a_surface_the_child_floats_still_takes_a_whole_press() {
    let seen = Rc::new(Seen::default());
    let leaf = Rc::clone(&seen);
    let mut h = Harness::new(ignoring(true), move |app: &mut App| {
        let leaf = Rc::clone(&leaf);
        any(row().child(wrapped(
            app,
            overlay_portal(Leaf(Rc::default()))
                .overlay(Some(Leaf(leaf)))
                .placement(OverlayPlacement::on(OverlaySide::Bottom)),
        )))
    });
    h.frame();
    // Below the 40 px anchor, past the placement offset.
    h.press(Point::new(30.0, 60.0));
    assert_eq!(seen.take(), vec!["down", "up"]);
    assert_eq!(seen.fired.get(), 1);
}

#[test]
fn a_wrapped_sliver_is_still_a_sliver() {
    let seen = Rc::new(Seen::default());
    let leaf = Rc::clone(&seen);
    let mut h = Harness::new(ignoring(false), move |app: &mut App| {
        any(custom_scroll_view((wrapped(
            app,
            sliver_box(Leaf(Rc::clone(&leaf))),
        ),)))
    });
    h.press(INSIDE);
    assert_eq!(seen.take(), Vec::<&str>::new());
    h.set_ignoring(false);
    h.press(INSIDE);
    assert_eq!(seen.fired.get(), 1);
}
