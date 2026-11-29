//! A widget written only against `frust::authoring` answers routed accessibility actions:
//! `Increment` through `Tester::perform_action`, `SetValue` through `perform_action_with`,
//! and a control inside the topmost modal surface answers them while the page below it does not.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use frust::authoring::{
    Action, ActionData, AnyView, BoxConstraints, BuildCtx, ChangeFlags, ChildPod, EventCtx,
    EventResult, InputEvent, LayoutCtx, OverlayKeys, OverlaySlot, PaintCtx, PaintScene, Role,
    SemanticsAction, SemanticsCtx, Size, View, Widget, any,
};
use frust::column;
use frust::testing::Tester;
use frust::testing::find;

const SIZE: Size = Size::new(200.0, 200.0);

#[derive(Default)]
struct Level {
    value: f64,
    routed: Vec<Option<u16>>,
    /// The label of every dial that answered an action, in order.
    answered: Vec<&'static str>,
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
/// floated pod's nodes itself, since the root walks no floated pod for semantics.
struct ModalSurface {
    content: AnyView<Level>,
}

struct ModalSurfaceWidget {
    slot: OverlaySlot<Level>,
}

impl View<Level> for ModalSurface {
    type Element = ModalSurfaceWidget;
    fn build(&self, ctx: &mut BuildCtx<'_>) -> ModalSurfaceWidget {
        let mut slot = OverlaySlot::new();
        slot.set_keys(OverlayKeys::Modal);
        slot.rebuild(None, Some(&self.content), ctx);
        ModalSurfaceWidget { slot }
    }
    fn rebuild(
        &self,
        prev: &Self,
        el: &mut ModalSurfaceWidget,
        ctx: &mut BuildCtx<'_>,
    ) -> ChangeFlags {
        el.slot
            .rebuild(Some(&prev.content), Some(&self.content), ctx)
    }
}

impl Widget for ModalSurfaceWidget {
    fn layout(&mut self, ctx: &mut LayoutCtx, bc: &BoxConstraints) -> Size {
        self.slot.layout(ctx);
        bc.constrain(Size::new(10.0, 10.0))
    }
    fn paint(&mut self, ctx: &mut PaintCtx, _scene: &mut dyn PaintScene) {
        let size = ctx.size();
        self.slot.paint(ctx, size);
    }
    fn event(&mut self, ctx: &mut EventCtx, event: &InputEvent) -> EventResult {
        self.slot
            .event_ambient(ctx, event)
            .unwrap_or(EventResult::Ignored)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        self.slot
            .visit_focus_pod(&mut |pod| pod.semantics_child(ctx));
    }
    fn visit_focus_children(&self, visitor: &mut dyn FnMut(&ChildPod)) {
        self.slot.visit_focus_pod(visitor);
    }
}

fn modal(label: &'static str, level: &Level) -> ModalSurface {
    ModalSurface {
        content: any(labelled_dial(label, level)),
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
