//! The list the Add screen chooses its asset from, in the form's own place.

use std::rc::Rc;

use frust::{
    Align, Alignment, Component, CrossAxisAlignment, EdgeInsets, Get, Padding, Set, SizedBox, View,
    column, component, container, row, scroll_view, text,
};

use super::Draft;
use crate::data::{AssetId, Tone};
use crate::widgets::{AssetRow, LetterDisc, RoundButton};
use crate::{icons, theme};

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
        let Draft {
            asset, choosing, ..
        } = self.draft;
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
                        choosing.set(false);
                    })),
                }))
            },
        );

        column()
            .cross_axis(CrossAxisAlignment::Stretch)
            .child(Padding(
                EdgeInsets {
                    left: theme::GUTTER,
                    right: theme::GUTTER,
                    top: theme::HEADER_TOP,
                    bottom: theme::HEADER_BOTTOM,
                },
                row()
                    .cross_axis(CrossAxisAlignment::Center)
                    .child(component(RoundButton {
                        icon: icons::BACK,
                        label: "Back".to_string(),
                        ink: theme::TEXT,
                        icon_size: 24.0,
                        on_press: Rc::new(move || choosing.set(false)),
                    }))
                    .flex(
                        1,
                        SizedBox(None, Some(f64::from(theme::TITLE.line))).child(Align(
                            Alignment::CENTER,
                            text("Choose an asset")
                                .style(theme::TITLE.style(theme::TEXT))
                                .heading(1),
                        )),
                    )
                    .child(SizedBox(Some(theme::CONTROL_SIZE), None)),
            ))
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
