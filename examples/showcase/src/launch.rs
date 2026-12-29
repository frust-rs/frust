//! The launch screen. A placeholder: card b8-02b fills this file.

use frust::{
    Alignment, ButtonStyle, Component, CrossAxisAlignment, MainAxisAlignment, View, button, column,
    container, text,
};

use crate::nav::AppNav;
use crate::theme;

/// The first screen, on black. Every way on ends in [`AppNav::enter_app`].
pub struct LaunchScreen {
    /// Enters the app.
    pub nav: AppNav,
}

impl Component for LaunchScreen {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let nav = self.nav.clone();
        container(frust::Align(
            Alignment::CENTER,
            column()
                .main_axis(MainAxisAlignment::Center)
                .cross_axis(CrossAxisAlignment::Center)
                .gap(24.0)
                .child(text("Portfolio").style(theme::HEADLINE.style(theme::TEXT)))
                .child(
                    button("Continue", move |_: &mut ()| nav.enter_app())
                        .style(ButtonStyle::Primary)
                        .label_style(theme::TITLE.style(theme::ON_LIGHT)),
                ),
        ))
        .fill(theme::GROUND)
        .expand()
    }
}
