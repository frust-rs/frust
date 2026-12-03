//! A widget written only against `frust::authoring` answers routed accessibility actions:
//! `Increment` through `Tester::perform_action`, `SetValue` through `perform_action_with`,
//! and a control inside the topmost modal surface answers them while the page below it does not.
//! A floated surface's nodes are published by its owner, so a `Click` reaches a floated button
//! (routed into a shown non-modal float, with no pointer event) and, under a modal, a floated
//! control outside the modal is refused.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use std::cell::RefCell;
use std::rc::Rc;

use frust::authoring::{
    Action, ActionData, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx,
    EventResult, InputEvent, LayoutCtx, OverlayKeys, OverlaySlot, PaintCtx, PaintScene, Role,
    SemanticsAction, SemanticsCtx, Size, View, Widget, any, build_child, rebuild_child,
    route_event_single, teardown_child,
};
use frust::testing::Tester;
use frust::testing::find;
use frust::{
    Component, OverlayPlacement, OverlaySide, button, column, component, overlay_portal,
    provide_context, use_context,
};

const SIZE: Size = Size::new(200.0, 200.0);

#[derive(Default)]
struct Level {
    value: f64,
    routed: Vec<Option<u16>>,
    /// The label of every dial that answered an action, in order.
    answered: Vec<&'static str>,
    /// The label of every clicker a routed action reached, answered or not.
    clicks_seen: Vec<&'static str>,
    /// Activations of the in-tree button drawn under a float.
    under: u32,
    /// Activations of the button inside that float.
    over: u32,
    /// Pointer events that reached a [`PointerSpy`]'s subtree.
    spied_pointers: u32,
}

/// A slider-shaped leaf publishing one node that advertises Increment and SetValue.
struct DialWidget {
    label: &'static str,
    value: f64,
}

impl DialWidget {
    fn answer(&self, ctx: &mut EventCtx, routed: &SemanticsAction) -> EventResult {
        let level = ctx.state_mut::<Level>();
        let next = match routed.action {
            Action::Increment => level.value + 1.0,
            Action::SetValue => match routed.numeric_value() {
                Some(value) => value,
                None => return EventResult::Ignored,
            },
            _ => return EventResult::Ignored,
        };
        level.value = next;
        level.answered.push(self.label);
        ctx.request_redraw();
        EventResult::Handled
    }
}

impl Widget for DialWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(120.0, 24.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Semantics(routed) = event else {
            return EventResult::Ignored;
        };
        let slot = ctx.semantics_slot();
        ctx.state_mut::<Level>().routed.push(slot);
        if slot != Some(0) {
            return EventResult::Ignored;
        }
        self.answer(ctx, routed)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let (label, value) = (self.label, self.value);
        ctx.push_node(Role::Slider, |node| {
            node.set_label(label);
            node.set_numeric_value(value);
            node.add_action(Action::Increment);
            node.add_action(Action::SetValue);
        });
    }
}

struct Dial {
    label: &'static str,
    value: f64,
}

impl View<Level> for Dial {
    type Element = DialWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> DialWidget {
        DialWidget {
            label: self.label,
            value: self.value,
        }
    }
    fn rebuild(&self, prev: &Self, el: &mut DialWidget, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        if self.value == prev.value {
            return ChangeFlags::NONE;
        }
        el.value = self.value;
        ChangeFlags::PAINT
    }
}

fn dial(level: &mut Level) -> Dial {
    labelled_dial("Volume", level)
}

fn labelled_dial(label: &'static str, level: &Level) -> Dial {
    Dial {
        label,
        value: level.value,
    }
}

#[test]
fn increment_reaches_the_widget_through_perform_action() {
    let mut tester = Tester::new(Level::default(), dial, SIZE);
    let volume = find::label(Role::Slider, "Volume");
    let outcome = tester.perform_action(&volume, Action::Increment);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    assert_eq!(tester.state().value, 1.0);
    assert_eq!(
        tester.state().routed,
        vec![Some(0)],
        "the owner sees its node's slot"
    );

    let outcome = tester.perform_action(&volume, Action::Decrement);
    assert!(
        !outcome.handled,
        "an action the node does not advertise is refused"
    );
    assert_eq!(tester.state().routed.len(), 1, "and never dispatched");
}

#[test]
fn set_value_carries_its_number_through_perform_action_with() {
    let mut tester = Tester::new(Level::default(), dial, SIZE);
    let volume = find::label(Role::Slider, "Volume");
    let outcome =
        tester.perform_action_with(&volume, Action::SetValue, ActionData::NumericValue(7.5));
    assert!(outcome.handled);
    assert_eq!(tester.state().value, 7.5);

    let outcome = tester.perform_action_with(
        &volume,
        Action::SetValue,
        ActionData::NumericValue(f64::NAN),
    );
    assert!(!outcome.handled, "a non-finite number is declined");
    assert_eq!(tester.state().value, 7.5);
}

/// A modal surface floating `content`. Like a design system's anchored host, it publishes the
/// floated pod's nodes itself through its slot, since the root walks no floated pod for semantics.
struct ModalSurface<S: 'static> {
    content: AnyView<S>,
    /// Whether the owner forwards its overlay events; `false` registers the surface but drops them.
    delivers: bool,
}

struct ModalSurfaceWidget<S: 'static> {
    slot: OverlaySlot<S>,
    delivers: bool,
}

impl<S: 'static> View<S> for ModalSurface<S> {
    type Element = ModalSurfaceWidget<S>;
    fn build(&self, ctx: &mut BuildCtx<'_>) -> ModalSurfaceWidget<S> {
        let mut slot = OverlaySlot::new();
        slot.set_keys(OverlayKeys::Modal);
        slot.rebuild(None, Some(&self.content), ctx);
        ModalSurfaceWidget {
            slot,
            delivers: self.delivers,
        }
    }
    fn rebuild(
        &self,
        prev: &Self,
        el: &mut ModalSurfaceWidget<S>,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        el.slot
            .rebuild(Some(&prev.content), Some(&self.content), ctx)
    }
}

impl<S: 'static> Widget for ModalSurfaceWidget<S> {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.slot.layout(ctx);
        bc.constrain(Size::new(10.0, 10.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        let size = ctx.size();
        self.slot.paint(ctx, size);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if !self.delivers && matches!(event, InputEvent::Overlay(_)) {
            return EventResult::Ignored;
        }
        self.slot
            .event_ambient(ctx, event)
            .unwrap_or(EventResult::Ignored)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.slot.semantics(ctx);
    }
    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.slot.visit_focus_pod(visitor);
    }
}

fn modal(label: &'static str, level: &Level) -> ModalSurface<Level> {
    ModalSurface {
        content: any(labelled_dial(label, level)),
        delivers: true,
    }
}

#[test]
fn routed_action_reaches_a_control_inside_the_topmost_modal() {
    let mut tester = Tester::new(
        Level::default(),
        |level: &mut Level| {
            column()
                .child(labelled_dial("Volume", level))
                .child(modal("Dialog volume", level))
        },
        SIZE,
    );
    let inside = find::label(Role::Slider, "Dialog volume");
    let outcome = tester.perform_action(&inside, Action::Increment);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    assert_eq!(
        tester.state().value,
        1.0,
        "the control inside the modal stepped"
    );
    assert_eq!(tester.state().answered, vec!["Dialog volume"]);

    let outcome =
        tester.perform_action_with(&inside, Action::SetValue, ActionData::NumericValue(4.0));
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(tester.state().value, 4.0);

    let below = find::label(Role::Slider, "Volume");
    let outcome = tester.perform_action(&below, Action::Increment);
    assert!(!outcome.handled, "the page under the modal stays refused");
    assert_eq!(tester.state().value, 4.0);
    assert_eq!(tester.state().answered, vec!["Dialog volume"; 2]);
}

#[test]
fn routed_action_is_refused_for_an_overlay_below_the_topmost_modal() {
    let mut tester = Tester::new(
        Level::default(),
        |level: &mut Level| {
            column()
                .child(modal("Lower", level))
                .child(modal("Upper", level))
        },
        SIZE,
    );
    let lower = find::label(Role::Slider, "Lower");
    let outcome = tester.perform_action(&lower, Action::Increment);
    assert!(
        !outcome.handled,
        "a surface under the topmost modal is refused"
    );
    assert_eq!(tester.state().value, 0.0);

    let upper = find::label(Role::Slider, "Upper");
    let outcome = tester.perform_action(&upper, Action::Increment);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(tester.state().answered, vec!["Upper"]);
}

#[test]
fn routed_action_is_refused_when_no_owner_delivers_it() {
    let mut tester = Tester::new(
        Level::default(),
        |level: &mut Level| {
            column()
                .child(labelled_dial("Volume", level))
                .child(ModalSurface {
                    content: any(labelled_dial("Unreached", level)),
                    delivers: false,
                })
        },
        SIZE,
    );
    let inside = find::label(Role::Slider, "Unreached");
    let outcome = tester.perform_action(&inside, Action::Increment);
    assert!(
        !outcome.handled,
        "an action no owner forwards stays refused: {outcome:?}"
    );
    assert_eq!(tester.state().value, 0.0);
    assert!(
        tester.state().routed.is_empty(),
        "no dial saw the action, inside the surface or under it"
    );
}

/// Every Increment a page slider answered: the page value it wrote and the context it saw.
type PageProbe = Rc<RefCell<Vec<(f64, Option<&'static str>)>>>;

/// A nested component's own state, a different type from the root's [`Level`].
struct PageState {
    value: f64,
    probe: PageProbe,
}

/// What the page provides under its own owner; visible only inside that owner's scope.
#[derive(Clone)]
struct PageScope(&'static str);

/// A slider-shaped leaf over [`PageState`], answering Increment like the dial does.
struct PageDialWidget {
    value: f64,
}

impl Widget for PageDialWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(120.0, 24.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Semantics(routed) = event else {
            return EventResult::Ignored;
        };
        if ctx.semantics_slot() != Some(0) || routed.action != Action::Increment {
            return EventResult::Ignored;
        }
        let scope = use_context::<PageScope>().map(|scope| scope.0);
        let page = ctx.state_mut::<PageState>();
        page.value += 1.0;
        page.probe.borrow_mut().push((page.value, scope));
        ctx.request_redraw();
        EventResult::Handled
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let value = self.value;
        ctx.push_node(Role::Slider, |node| {
            node.set_label("Page volume");
            node.set_numeric_value(value);
            node.add_action(Action::Increment);
        });
    }
}

struct PageDial {
    value: f64,
}

impl View<PageState> for PageDial {
    type Element = PageDialWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> PageDialWidget {
        PageDialWidget { value: self.value }
    }
    fn rebuild(
        &self,
        prev: &Self,
        el: &mut PageDialWidget,
        _ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        if self.value == prev.value {
            return ChangeFlags::NONE;
        }
        el.value = self.value;
        ChangeFlags::PAINT
    }
}

/// A page component owning a modal whose content is a slider bound to the page's own state.
struct Page {
    probe: PageProbe,
}

impl Component for Page {
    type State = PageState;

    fn init(&self) -> PageState {
        provide_context(PageScope("page"));
        PageState {
            value: 0.0,
            probe: Rc::clone(&self.probe),
        }
    }

    fn build(&self, state: &mut PageState) -> impl View<PageState> {
        ModalSurface {
            content: any(PageDial { value: state.value }),
            delivers: true,
        }
    }
}

#[test]
fn routed_action_reaches_a_modal_owned_inside_a_nested_component() {
    let probe = PageProbe::default();
    let page_probe = Rc::clone(&probe);
    let mut tester = Tester::new(
        Level::default(),
        move |level: &mut Level| {
            column()
                .child(labelled_dial("Volume", level))
                .child(component(Page {
                    probe: Rc::clone(&page_probe),
                }))
        },
        SIZE,
    );
    let inside = find::label(Role::Slider, "Page volume");
    let outcome = tester.perform_action(&inside, Action::Increment);
    assert!(outcome.handled && outcome.needs_redraw, "{outcome:?}");
    assert_eq!(
        *probe.borrow(),
        vec![(1.0, Some("page"))],
        "the slider wrote the page's own state, under the page's owner"
    );
    assert_eq!(tester.state().value, 0.0, "the root state is untouched");

    let below = find::label(Role::Slider, "Volume");
    let outcome = tester.perform_action(&below, Action::Increment);
    assert!(
        !outcome.handled,
        "the root page under the modal stays refused"
    );
    assert_eq!(probe.borrow().len(), 1);
}

#[test]
fn a_routed_click_activates_a_floated_button() {
    let mut tester = Tester::new(
        Level::default(),
        |level: &mut Level| {
            overlay_portal(labelled_dial("Volume", level))
                .overlay(Some(button("Save", |level: &mut Level| level.value += 1.0)))
        },
        SIZE,
    );
    let save = find::label(Role::Button, "Save");
    let outcome = tester.perform_action(&save, Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(tester.state().value, 1.0, "the floated button fired");
}

/// A button-shaped leaf that answers a routed `Click` and ignores the pointer, so a `Click` it
/// answers came through action routing and never through the tap fallback.
struct ClickerWidget {
    label: &'static str,
}

impl Widget for ClickerWidget {
    fn layout(&mut self, _ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        bc.constrain(Size::new(80.0, 24.0))
    }
    fn paint(&mut self, _ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {}
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        let InputEvent::Semantics(routed) = event else {
            return EventResult::Ignored;
        };
        if ctx.semantics_slot() != Some(0) {
            return EventResult::Ignored;
        }
        let level = ctx.state_mut::<Level>();
        level.clicks_seen.push(self.label);
        if routed.action != Action::Click {
            return EventResult::Ignored;
        }
        level.answered.push(self.label);
        EventResult::Handled
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let label = self.label;
        ctx.push_node(Role::Button, |node| {
            node.set_label(label);
            node.add_action(Action::Click);
        });
    }
}

struct Clicker(&'static str);

impl View<Level> for Clicker {
    type Element = ClickerWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> ClickerWidget {
        ClickerWidget { label: self.0 }
    }
    fn rebuild(&self, _: &Self, _: &mut ClickerWidget, _ctx: &mut BuildCtx<'_>) -> ChangeFlags {
        ChangeFlags::NONE
    }
}

#[test]
fn a_routed_click_reaches_the_modal_float_and_is_refused_below_it() {
    let mut tester = Tester::new(
        Level::default(),
        |level: &mut Level| {
            column()
                .child(
                    overlay_portal(labelled_dial("Volume", level)).overlay(Some(Clicker("Below"))),
                )
                .child(ModalSurface {
                    content: any(Clicker("Inside")),
                    delivers: true,
                })
        },
        SIZE,
    );
    let inside = find::label(Role::Button, "Inside");
    let below = find::label(Role::Button, "Below");

    let outcome = tester.perform_action(&inside, Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(
        tester.state().answered,
        vec!["Inside"],
        "the modal float's own node is accepted"
    );

    tester.perform_action(&below, Action::Click);
    assert_eq!(
        tester.state().answered,
        vec!["Inside"],
        "a non-modal float under the modal is refused"
    );
    assert_eq!(
        tester.state().clicks_seen,
        vec!["Inside"],
        "the refused action reached no clicker at all"
    );
}

#[test]
fn a_routed_click_on_a_button_under_a_non_modal_float_activates_that_button() {
    let mut tester = Tester::new(
        Level::default(),
        |_: &mut Level| {
            overlay_portal(button("Under", |level: &mut Level| level.under += 1))
                .overlay(Some(button("Over", |level: &mut Level| level.over += 1)))
                // A negative gap draws the float over the anchor, covering its centre.
                .placement(
                    OverlayPlacement::on(OverlaySide::Bottom)
                        .offset(-20.0)
                        .flip(false),
                )
        },
        SIZE,
    );
    let under = find::label(Role::Button, "Under");
    let over = find::label(Role::Button, "Over");

    let outcome = tester.perform_action(&under, Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(tester.state().under, 1, "the covered button fired");
    assert_eq!(tester.state().over, 0, "the float's button did not");

    let outcome = tester.perform_action(&over, Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(tester.state().over, 1, "the float's own button still fires");
    assert_eq!(tester.state().under, 1);
}

/// A transparent wrapper counting every pointer event that reaches it or its child, so a
/// routed answer can be told from a synthesized tap.
struct PointerSpy {
    child: AnyView<Level>,
}

struct PointerSpyWidget {
    child: ChildPod,
}

impl View<Level> for PointerSpy {
    type Element = PointerSpyWidget;
    fn build(&self, ctx: &mut BuildCtx<'_>) -> PointerSpyWidget {
        PointerSpyWidget {
            child: build_child(&self.child, ctx),
        }
    }
    fn rebuild(
        &self,
        prev: &Self,
        el: &mut PointerSpyWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        rebuild_child(&prev.child, &self.child, &mut el.child, ctx)
    }
    fn teardown(&self, el: &mut PointerSpyWidget, ctx: &mut BuildCtx<'_>) {
        teardown_child(&self.child, &mut el.child, ctx);
    }
}

impl Widget for PointerSpyWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.child.layout_child(ctx, bc)
    }
    fn paint(&mut self, ctx: &mut PaintCtx, scene: &mut dyn PaintScene) {
        self.child.paint_child(ctx, scene);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        if matches!(event, InputEvent::Pointer(_)) {
            ctx.state_mut::<Level>().spied_pointers += 1;
        }
        route_event_single(&mut self.child, ctx, event)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.child.semantics_child(ctx);
    }
}

#[test]
fn a_routed_click_reaches_a_button_in_a_non_modal_float_without_a_pointer_event() {
    let mut tester = Tester::new(
        Level::default(),
        |level: &mut Level| {
            overlay_portal(labelled_dial("Volume", level)).overlay(Some(PointerSpy {
                child: any(button("Save", |level: &mut Level| level.over += 1)),
            }))
        },
        SIZE,
    );
    let save = find::label(Role::Button, "Save");
    let outcome = tester.perform_action(&save, Action::Click);
    assert!(outcome.handled, "{outcome:?}");
    assert_eq!(tester.state().over, 1, "the floated button fired once");
    assert_eq!(
        tester.state().spied_pointers,
        0,
        "the answer was routed: no pointer event reached the float"
    );
}
