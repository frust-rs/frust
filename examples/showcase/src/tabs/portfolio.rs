//! The Portfolio tab. A placeholder: card b8-02c fills this file.

use frust::{Align, Alignment, Component, SizedBox, View, safe_area, scroll_view, text};

use super::TabProps;
use crate::theme;

/// What the tab keeps while another one shows: signals, so a clone is the same
/// state. The scroll position needs no place here: the shell restores it.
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
        scroll_view(
            safe_area(SizedBox(None, Some(1200.0)).child(Align(
                Alignment::new(0.0, -0.5),
                text("Value, chart and holdings").style(theme::SECTION.style(theme::TEXT)),
            )))
            .top(false),
        )
        .controller(self.props.scroll.clone())
    }
}
