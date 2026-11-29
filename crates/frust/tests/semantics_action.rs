//! A widget written only against `frust::authoring` answers routed accessibility actions:
//! `Increment` through `Tester::perform_action`, `SetValue` through `perform_action_with`.
//!
//! Needs the facade's `test-support` feature (`cargo test -p frust-ui --features test-support`);
//! without it the file compiles to nothing.

#![cfg(feature = "test-support")]

use frust::authoring::{
    Action, ActionData, BoxConstraints, BuildCtx, ChangeFlags, EventCtx, EventResult, InputEvent,
    LayoutCtx, PaintCtx, PaintScene, Role, SemanticsAction, SemanticsCtx, Size, View, Widget,
};
use frust::testing::Tester;
use frust::testing::find;

const SIZE: Size = Size::new(200.0, 200.0);

#[derive(Default)]
struct Level {
    value: f64,
    routed: Vec<Option<u16>>,
}

/// A slider-shaped leaf publishing one node that advertises Increment and SetValue.
struct DialWidget {
    value: f64,
}

impl DialWidget {
    fn answer(ctx: &mut EventCtx, routed: &SemanticsAction) -> EventResult {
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
        Self::answer(ctx, routed)
    }
    fn semantics(&self, ctx: &mut SemanticsCtx) {
        let value = self.value;
        ctx.push_node(Role::Slider, |node| {
            node.set_label("Volume");
            node.set_numeric_value(value);
            node.add_action(Action::Increment);
            node.add_action(Action::SetValue);
        });
    }
}

struct Dial {
    value: f64,
}

impl View<Level> for Dial {
    type Element = DialWidget;
    fn build(&self, _ctx: &mut BuildCtx<'_>) -> DialWidget {
        DialWidget { value: self.value }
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
    Dial { value: level.value }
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
