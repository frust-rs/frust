//! Add a transaction. A placeholder: card b8-02d fills this file.

use frust::{
    Align, Alignment, ButtonStyle, Component, CrossAxisAlignment, MainAxisAlignment, View, button,
    column, text,
};

use crate::data::AssetId;
use crate::nav::SheetScope;
use crate::theme;

/// The sheet's body.
pub struct AddSheet {
    /// The asset chosen at first, if there is one.
    pub asset: Option<AssetId>,
    /// Closes or replaces the sheet.
    pub scope: SheetScope,
}

impl Component for AddSheet {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let scope = self.scope.clone();
        Align(
            Alignment::CENTER,
            column()
                .main_axis(MainAxisAlignment::Center)
                .cross_axis(CrossAxisAlignment::Center)
                .gap(24.0)
                .child(text("Add transaction").style(theme::SECTION.style(theme::TEXT)))
                .child(
                    button("Close", move |_: &mut ()| scope.close())
                        .style(ButtonStyle::Primary)
                        .label_style(theme::TITLE.style(theme::ON_LIGHT)),
                ),
        )
    }
}
