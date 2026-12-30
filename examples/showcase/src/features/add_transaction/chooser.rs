//! The list the Add screen chooses its asset from, in the form's own place.

use std::rc::Rc;

use frust::{
    Component, CrossAxisAlignment, EdgeInsets, Get, Padding, Set, View, column, component,
    container, scroll_view,
};

use super::view::{Draft, Screen, ScreenHeader};
use crate::data::models::{AssetId, Tone};
use crate::theme;
use crate::ui::widgets::{AssetRow, LetterDisc};

/// Every asset, the chosen one marked. A tap on one chooses it and goes back to
/// the form; the back button only goes back.
pub struct Chooser {
    /// The transaction being written.
    pub draft: Draft,
}

impl Component for Chooser {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        let Draft { asset, screen, .. } = self.draft;
        let chosen = asset.get();
        let rows = AssetId::ALL.into_iter().fold(
            column().cross_axis(CrossAxisAlignment::Stretch),
            |rows, id| {
                let figure = if chosen == Some(id) { "Selected" } else { "" };
                rows.child(component(AssetRow {
                    disc: LetterDisc::row(id.asset()),
                    name: id.asset().name,
                    line: None,
                    figure: figure.to_string(),
                    tone: Tone::Plain,
                    on_press: Some(Rc::new(move || {
                        asset.set(Some(id));
                        screen.set(Screen::Form);
                    })),
                }))
            },
        );

        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(component(ScreenHeader {
                title: "Choose an asset",
                screen,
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
