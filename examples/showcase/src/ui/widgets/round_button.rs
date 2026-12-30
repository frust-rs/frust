//! The round button with one icon: add, back, close, the star.

use std::rc::Rc;

use frust::{Color, Component, StrokedIconSource, View, container, icon_button};

use crate::theme;

/// A disc of [`theme::CONTROL_SIZE`] with `icon` in its middle. The whole disc
/// takes the tap.
#[derive(Clone)]
pub struct RoundButton {
    /// The icon, from `ui/icons.rs`.
    pub icon: StrokedIconSource,
    /// What a screen reader calls the button; nothing shows it.
    pub label: String,
    /// The icon's colour.
    pub ink: Color,
    /// The icon's side: 24 px in the design, 22 px for the star.
    pub icon_size: f64,
    /// What a tap does.
    pub on_press: Rc<dyn Fn()>,
}

impl Component for RoundButton {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let press = Rc::clone(&self.on_press);
        container(
            icon_button(self.icon, self.label.clone(), move |_: &mut ()| press())
                .ink(self.ink)
                .icon_size(self.icon_size)
                .slot_size(theme::CONTROL_SIZE),
        )
        .fill(theme::CONTROL)
        .border(theme::CONTROL_BORDER, 1.0)
        .radius(theme::CONTROL_RADIUS)
    }
}

#[cfg(test)]
mod tests {
    use frust::accesskit::Role;
    use frust::kurbo::Size;
    use frust::testing::{Tester, TesterOptions, find};
    use frust::{Align, Alignment, GetUntracked, RwSignal, Update, component};

    use super::*;
    use crate::ui::icons;

    #[test]
    fn the_whole_disc_takes_the_tap_and_nothing_beside_it_does() {
        let options = TesterOptions::default().theme(theme::theme());
        let mut tester = Tester::new_with(Size::new(100.0, 100.0), &options, || {
            let taps = RwSignal::new(0);
            (taps, move |_: &mut RwSignal<u32>| {
                Align(
                    Alignment::TOP_LEFT,
                    component(RoundButton {
                        icon: icons::CLOSE,
                        label: "Close".to_string(),
                        ink: theme::TEXT,
                        icon_size: 24.0,
                        on_press: Rc::new(move || taps.update(|taps| *taps += 1)),
                    }),
                )
            })
        });
        tester.pump_and_settle();
        let bounds = tester.bounds(&find::label(Role::Button, "Close"));
        assert_eq!((bounds.width(), bounds.height()), (44.0, 44.0));

        tester.tap((22.0, 22.0));
        tester.tap((4.0, 22.0));
        assert_eq!(tester.state().get_untracked(), 2);
        tester.tap((60.0, 22.0));
        assert_eq!(tester.state().get_untracked(), 2);
    }
}
