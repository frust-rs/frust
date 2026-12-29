//! The Insights tab. A placeholder: card b8-02c fills this file.

use frust::{Align, Alignment, Component, View, text};

use super::TabProps;
use crate::theme;

/// What the tab keeps while another one shows: signals, so a clone is the same
/// state.
#[derive(Clone, Copy, Default)]
pub struct InsightsState {}

/// The tab's body, over the plum wash.
pub struct InsightsTab {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub state: InsightsState,
}

impl Component for InsightsTab {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        Align(
            Alignment::CENTER,
            text("Allocation and findings").style(theme::SECTION.style(theme::TEXT)),
        )
    }
}
