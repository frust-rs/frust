//! The Portfolio tab. A placeholder: card b8-02c fills this file.

use frust::{Align, Alignment, Component, View, text};

use super::TabProps;
use crate::theme;

/// What the tab keeps while another one shows: signals, so a clone is the same
/// state.
#[derive(Clone, Copy, Default)]
pub struct PortfolioState {}

/// The tab's body, over the navy wash.
pub struct PortfolioTab {
    /// Navigation and the scroll position.
    pub props: TabProps,
    /// The state the shell keeps for it.
    pub state: PortfolioState,
}

impl Component for PortfolioTab {
    type State = ();

    fn init(&self) {}

    fn build(&self, _state: &mut ()) -> impl View<()> {
        Align(
            Alignment::CENTER,
            text("Value, chart and holdings").style(theme::SECTION.style(theme::TEXT)),
        )
    }
}
