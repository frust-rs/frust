//! The button over a list's figure column.

use std::rc::Rc;

use frust::{
    Component, CrossAxisAlignment, GestureDetector, SizedBox, View, icon, row, semantics, text,
};

use crate::theme;
use crate::ui::icons;

/// The icon's size, and the space before it.
const ICON: f64 = 18.0;
const GAP: f64 = 4.0;

/// Names what the figure column shows, and a tap asks for the next: the list
/// holds the choice. [`theme::CONTROL_SIZE`] high.
pub struct FigureSwitch {
    /// The column's name.
    pub shown: &'static str,
    /// What a tap does.
    pub on_press: Rc<dyn Fn()>,
}

impl Component for FigureSwitch {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let press = Rc::clone(&self.on_press);
        semantics(
            GestureDetector(
                SizedBox(None, Some(theme::CONTROL_SIZE)).child(
                    row()
                        .cross_axis(CrossAxisAlignment::Center)
                        .gap(GAP)
                        .child(text(self.shown).style(theme::CHANGE.style(theme::TEXT_MUTED)))
                        .child(
                            icon(icons::CHEVRON_UP_DOWN)
                                .size(ICON)
                                .color(theme::TEXT_MUTED),
                        ),
                ),
            )
            .on_tap(move |_: &mut ()| press()),
        )
        .button()
        .label("Change what the numbers show")
        .value(self.shown)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use frust::accesskit::Role;
    use frust::component;
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};

    use super::*;

    #[test]
    fn it_names_the_column_and_a_tap_is_reported() {
        let options = TesterOptions::default().theme(theme::theme());
        let presses = Rc::new(Cell::new(0));
        let counted = Rc::clone(&presses);
        let mut tester = Tester::new_with(Size::new(200.0, 100.0), &options, || {
            ((), move |_: &mut ()| {
                let counted = Rc::clone(&counted);
                component(FigureSwitch {
                    shown: "Today",
                    on_press: Rc::new(move || counted.set(counted.get() + 1)),
                })
            })
        });
        tester.pump_and_settle();
        let switch = find::label(Role::Button, "Change what the numbers show");
        assert!(tester.texts().iter().any(|shown| shown == "Today"));
        tester.tap(&switch);
        tester.pump_and_settle();
        assert_eq!(presses.get(), 1);
    }
}
