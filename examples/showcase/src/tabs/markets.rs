//! The Markets tab and its search field in the header. A placeholder: card
//! b8-02c fills this file.

use frust::{Align, Alignment, Component, RwSignal, SizedBox, View, safe_area, scroll_view, text};

use super::TabProps;
use crate::theme;

/// What the tab keeps while another one shows: signals, so a clone is the same
/// state. The scroll position needs no place here: the shell restores it.
#[derive(Clone, Copy)]
pub struct MarketsState {
    /// The search text: the header's field writes it, the body reads it.
    pub query: RwSignal<String>,
}

impl Default for MarketsState {
    fn default() -> Self {
        Self {
            query: RwSignal::new(String::new()),
        }
    }
}

/// The tab's body, over the teal wash.
pub struct MarketsTab {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub state: MarketsState,
}

impl Component for MarketsTab {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        scroll_view(
            safe_area(SizedBox(None, Some(1200.0)).child(Align(
                Alignment::new(0.0, -0.5),
                text("Indices, lists and search").style(theme::SECTION.style(theme::TEXT)),
            )))
            .top(false),
        )
        .controller(self.props.scroll.clone())
    }
}

/// The middle of the header on this tab, between the avatar and the add
/// button and [`theme::CONTROL_SIZE`] high: the search field's place.
pub struct MarketsHeader {
    /// The state it shares with the body.
    pub state: MarketsState,
}

impl Component for MarketsHeader {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        Align(
            Alignment::CENTER,
            text("Search").style(theme::ROW.style(theme::TEXT_MUTED)),
        )
    }
}
