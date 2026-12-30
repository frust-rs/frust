//! The wide button with a word on it: the launch screen's and a sheet's foot.

use std::rc::Rc;

use frust::{
    Align, Alignment, Color, Component, GestureDetector, SizedBox, View, container, semantics, text,
};

use crate::theme;

/// A button with round ends, as wide as it is allowed to be. The caller gives
/// it its place and its margins.
#[derive(Clone)]
pub struct PillButton {
    /// The text on it, and what a screen reader calls it.
    pub label: String,
    /// [`theme::LAUNCH_BUTTON`] or [`theme::SHEET_BUTTON`]; the ends' radius is
    /// half of it.
    pub height: f64,
    /// The button's colour.
    pub fill: Color,
    /// The text's colour.
    pub ink: Color,
    /// What a tap does.
    pub on_press: Rc<dyn Fn()>,
}

impl Component for PillButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let press = Rc::clone(&self.on_press);
        semantics(
            GestureDetector(
                SizedBox(None, Some(self.height)).child(
                    container(Align(
                        Alignment::CENTER,
                        text(self.label.clone()).style(theme::TITLE.style(self.ink)),
                    ))
                    .fill(self.fill)
                    .radius(self.height / 2.0),
                ),
            )
            .on_tap(move |_: &mut ()| press()),
        )
        .button()
        .label(self.label.clone())
    }
}

#[cfg(test)]
mod tests {
    use frust::accesskit::Role;
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};
    use frust::{EdgeInsets, GetUntracked, Padding, RwSignal, Update, column, component};

    use super::*;

    #[test]
    fn a_pill_fills_its_width_at_its_own_height_and_takes_a_tap_at_its_ends() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(Size::new(390.0, 200.0), &options, || {
            let taps = RwSignal::new(0);
            let pill = move |label: &str, height, by: u32| PillButton {
                label: label.to_string(),
                height,
                fill: theme::TEXT,
                ink: theme::ON_LIGHT,
                on_press: Rc::new(move || taps.update(|taps| *taps += by)),
            };
            (taps, move |_: &mut RwSignal<u32>| {
                Padding(
                    EdgeInsets::symmetric(theme::GUTTER, 0.0),
                    column()
                        .child(component(pill("Launch", theme::LAUNCH_BUTTON, 1)))
                        .child(component(pill("Sheet", theme::SHEET_BUTTON, 10))),
                )
            })
        });
        tester.pump_and_settle();
        let launch = tester.bounds(&find::label(Role::Button, "Launch"));
        assert_eq!(
            (launch.x0, launch.width(), launch.height()),
            (20.0, 350.0, 56.0)
        );
        let sheet = tester.bounds(&find::label(Role::Button, "Sheet"));
        assert_eq!(
            (sheet.y0, sheet.width(), sheet.height()),
            (56.0, 350.0, 54.0)
        );

        tester.tap((30.0, 28.0));
        assert_eq!(tester.state().get_untracked(), 1);
        tester.tap((360.0, 83.0));
        assert_eq!(tester.state().get_untracked(), 11);
    }
}
