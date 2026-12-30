//! The list the Add screen chooses its asset from, in the form's own place.

use std::rc::Rc;

use frust::{
    Component, CrossAxisAlignment, EdgeInsets, Padding, View, column, component, container,
    scroll_view,
};

use super::view::ScreenHeader;
use super::view_model::AddTransactionViewModel;
use crate::data::models::Tone;
use crate::theme;
use crate::ui::widgets::{AssetRow, LetterDisc};

/// Every asset, the chosen one marked. A tap on one chooses it and goes back to
/// the form; the back button only goes back.
pub struct Chooser {
    /// The transaction being written.
    pub vm: AddTransactionViewModel,
}

impl Component for Chooser {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let vm = self.vm;
        let rows = vm.choices().into_iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, choice| {
                let id = choice.asset.id;
                let figure = if choice.chosen { "Selected" } else { "" };
                rows.child(component(AssetRow {
                    disc: LetterDisc::row(&choice.asset),
                    name: choice.asset.name,
                    line: None,
                    figure: figure.to_string(),
                    tone: Tone::Plain,
                    on_press: Some(Rc::new(move || vm.choose_asset(id))),
                }))
            },
        );

        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(component(ScreenHeader {
                title: "Choose an asset",
                vm,
            }))
            .flex(
                1,
                scroll_view(Padding(
                    EdgeInsets::symmetric(theme::GUTTER, theme::HEADER_BOTTOM),
                    container(Padding(EdgeInsets::symmetric(0.0, 6.0), rows))
                        .fill(theme::SHEET)
                        .radius(theme::PANEL_RADIUS),
                )),
            )
    }
}
